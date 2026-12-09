use std::rc::Rc;

use gpui_kit::component::{Disableable as _, Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    div, relative, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
};
use theme::{AppTheme, Elevation, TypographyRole};

use crate::motion::{self, MotionSpring};

use super::{focus_ring, scaled, typography};

type ChangeHandler<T> = dyn Fn(&T, &mut Window, &mut App);

pub struct SegmentedItem<T> {
    value: T,
    label: SharedString,
    icon: Option<Icon>,
}

impl<T> SegmentedItem<T> {
    pub fn text(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
        }
    }

    pub fn icon(value: T, icon: impl Into<Icon>, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: Some(icon.into()),
        }
    }
}

#[derive(IntoElement)]
pub struct SegmentedControl<T: Clone + PartialEq + 'static> {
    id: ElementId,
    items: Vec<SegmentedItem<T>>,
    selected: T,
    size: Option<Size>,
    disabled: bool,
    on_change: Option<Rc<ChangeHandler<T>>>,
}

impl<T: Clone + PartialEq + 'static> SegmentedControl<T> {
    pub fn new(id: impl Into<ElementId>, selected: T) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected,
            size: None,
            disabled: false,
            on_change: None,
        }
    }

    pub fn item(mut self, item: SegmentedItem<T>) -> Self {
        self.items.push(item);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Sizable for SegmentedControl<T> {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl<T: Clone + PartialEq + 'static> Disableable for SegmentedControl<T> {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for SegmentedControl<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let count = self.items.len();
        let index = self
            .items
            .iter()
            .position(|item| item.value == self.selected)
            .unwrap_or_default();
        let equal = equal_widths(&self.items);
        let indicator = if equal && count > 0 {
            let position = if cx.reduce_motion() {
                index as f32
            } else {
                motion::spring(
                    (self.id.clone(), "indicator"),
                    index as f32,
                    MotionSpring::Move,
                    window,
                    cx,
                )
            };
            Some(position.clamp(0., (count - 1) as f32) / count as f32)
        } else {
            None
        };
        let selection = self.selected.clone();
        let disabled = self.disabled;
        let handler = self.on_change.clone();
        let control_id = self.id.clone();
        let mut track = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .h(scaled(metrics.tab_height, cx))
            .bg(theme.colors.surface.sunken)
            .rounded(theme.style.radius.md)
            .border(theme.style.border.width)
            .border_color(theme.border_hairline())
            .cursor_default();
        if let Some(left) = indicator {
            track = track.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(left))
                    .w(relative(1. / count as f32))
                    .p_0p5()
                    .child(
                        div()
                            .size_full()
                            .rounded(theme.style.radius.sm)
                            .bg(theme.colors.surface.raised)
                            .shadow(theme.shadow(Elevation::Control)),
                    ),
            );
        }
        let segments: Vec<Stateful<Div>> = self
            .items
            .into_iter()
            .map(|item| {
                let selected = item.value == selection;
                let id = ElementId::from((control_id.clone(), item.label.clone()));
                let handler = handler.clone();
                let value = item.value;
                let label = item.label;
                let mut segment = div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .h_full()
                    .px(scaled(metrics.input_padding_x, cx))
                    .rounded(theme.style.radius.sm)
                    .tab_index(if disabled { -1 } else { 0 })
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .cursor_default()
                    .focus_visible(|style| style.shadow(vec![focus_ring(&theme, true)]))
                    .when(equal, |segment| segment.flex_auto());
                if selected {
                    segment = segment.text_color(theme.colors.text.primary);
                    if !equal {
                        segment = segment
                            .bg(theme.colors.surface.raised)
                            .shadow(theme.shadow(Elevation::Control));
                    }
                } else {
                    segment = segment.text_color(theme.colors.text.secondary);
                    if !disabled {
                        segment = segment
                            .hover(|style| {
                                style
                                    .bg(theme.colors.state.hover)
                                    .text_color(theme.colors.text.primary)
                            })
                            .active(|style| style.bg(theme.colors.state.pressed));
                    }
                }
                if let Some(icon) = item.icon {
                    segment = segment.child(
                        icon.with_size(Size::Size(scaled(metrics.icon, cx)))
                            .text_color(if selected {
                                theme.colors.text.primary
                            } else {
                                theme.colors.text.secondary
                            }),
                    );
                } else {
                    let role = if selected {
                        TypographyRole::Button
                    } else {
                        TypographyRole::Control
                    };
                    segment = segment.child(segment_text(size, role, label, cx));
                }
                if let (Some(handler), false) = (handler, selected || disabled) {
                    segment =
                        segment.on_click(move |_, window, cx| handler.as_ref()(&value, window, cx));
                }
                segment
            })
            .collect();
        track.children(segments).when(disabled, |track| {
            track.opacity(theme.style.disabled_opacity())
        })
    }
}

fn segment_text(
    size: Size,
    role: TypographyRole,
    label: SharedString,
    cx: &App,
) -> impl IntoElement {
    typography(div(), role, size, cx).child(label)
}

fn equal_widths<T>(items: &[SegmentedItem<T>]) -> bool {
    let Some(first) = items.first() else {
        return false;
    };
    if first.icon.is_some() {
        return items.iter().all(|item| item.icon.is_some());
    }
    items.iter().all(|item| {
        item.icon.is_none() && item.label.chars().count() == first.label.chars().count()
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::IconName;

    use super::{equal_widths, SegmentedItem};

    #[test]
    fn indicator_only_springs_when_items_share_a_width() {
        let icons = [
            SegmentedItem::icon(0, IconName::Copy, "Grid"),
            SegmentedItem::icon(1, IconName::Check, "List view"),
        ];
        assert!(equal_widths(&icons));
        let texts = [
            SegmentedItem::text(0, "Grid"),
            SegmentedItem::text(1, "List view"),
        ];
        assert!(!equal_widths(&texts));
        let mixed = [
            SegmentedItem::text(0, "Grid"),
            SegmentedItem::icon(1, IconName::Check, "List"),
        ];
        assert!(!equal_widths(&mixed));
    }
}
