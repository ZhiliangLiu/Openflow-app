use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Sizable, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, TextRun, Toggled, Window, div, relative,
};
use theme::{AppTheme, Elevation, FocusRingPlacement, Interaction, TypographyRole};

use crate::motion::{self, MotionSpring};

use super::{scaled, typography};

type ChangeHandler<T> = dyn Fn(&T, &mut Window, &mut App);

pub struct SegmentedItem<T> {
    id: Option<ElementId>,
    value: T,
    label: SharedString,
    icon: Option<Icon>,
}

impl<T> SegmentedItem<T> {
    pub fn text(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            value,
            label: label.into(),
            icon: None,
        }
    }

    pub fn icon(value: T, icon: impl Into<Icon>, label: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            value,
            label: label.into(),
            icon: Some(icon.into()),
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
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
        let selected_fill = theme.state_layer(theme.colors.surface.raised, Interaction::Selected);
        let count = self.items.len();
        let index = self
            .items
            .iter()
            .position(|item| item.value == self.selected);
        let equal = equal_widths(
            self.items
                .iter()
                .map(|item| item_glyph_width(item, size, window, cx)),
        );
        let indicator = index.filter(|_| equal).map(|index| {
            let position = if cx.reduce_motion() || !window.is_window_active() {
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
            position.clamp(0., (count - 1) as f32) / count as f32
        });
        let selection = self.selected.clone();
        let disabled = self.disabled;
        let handler = self.on_change.clone();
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
                            .bg(selected_fill)
                            .shadow(theme.shadow(Elevation::Control)),
                    ),
            );
        }
        let segments: Vec<_> = self
            .items
            .into_iter()
            .map(|item| {
                let selected = item.value == selection;
                let id = item.id.unwrap_or_else(|| item.label.clone().into());
                let focus_key = ElementId::Name(format!("{id}-focus").into());
                let focus = window
                    .use_keyed_state(focus_key, cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone()
                    .tab_stop(!disabled);
                let handler = handler.clone();
                let value = item.value;
                let label = item.label;
                let mut segment = div()
                    .id(id)
                    .test_support()
                    .track_focus(&focus)
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .h_full()
                    .min_w_0()
                    .px(scaled(metrics.input_padding_x, cx))
                    .rounded(theme.style.radius.sm)
                    .tab_stop(!disabled)
                    .role(Role::RadioButton)
                    .aria_label(label.clone())
                    .aria_toggled(if selected {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .cursor_default()
                    .focus_visible(|style| {
                        style.shadow(
                            theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.panel),
                        )
                    })
                    .when(equal, |segment| segment.flex_1());
                if selected {
                    segment = segment.text_color(theme.colors.text.primary);
                    if !equal {
                        segment = segment
                            .bg(selected_fill)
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
                    segment = segment
                        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                        .child(icon.with_size(Size::Size(scaled(metrics.icon, cx))));
                } else {
                    segment = segment.child(
                        typography(div(), TypographyRole::Control, size, cx)
                            .font_weight(if selected {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .truncate()
                            .child(label),
                    );
                }
                if let (Some(handler), false) = (handler, selected || disabled) {
                    let key_handler = handler.clone();
                    let key_value = value.clone();
                    segment = segment
                        .on_click(move |_, window, cx| handler.as_ref()(&value, window, cx))
                        .on_key_down(move |event: &gpui_kit::KeyDownEvent, window, cx| {
                            if !matches!(event.keystroke.key.as_str(), "space" | "enter") {
                                return;
                            }
                            key_handler.as_ref()(&key_value, window, cx);
                            cx.stop_propagation();
                        });
                }
                segment.test_support()
            })
            .collect();
        track.children(segments).when(disabled, |track| {
            track.opacity(theme.style.disabled_opacity())
        })
    }
}

fn equal_widths(mut widths: impl Iterator<Item = Option<(Pixels, Pixels)>>) -> bool {
    let Some(Some(first)) = widths.next() else {
        return false;
    };
    first.0 == first.1 && widths.all(|width| width == Some(first))
}

fn item_glyph_width<T>(
    item: &SegmentedItem<T>,
    size: Size,
    window: &mut Window,
    cx: &App,
) -> Option<(Pixels, Pixels)> {
    let theme = cx.global::<AppTheme>();
    if item.icon.is_some() {
        let width = scaled(theme.style.size_metrics(size).icon, cx);
        return Some((width, width));
    }
    let label = &item.label;
    if label.contains('\n') {
        return None;
    }
    let refinement = typography(div(), TypographyRole::Control, size, cx)
        .style()
        .text
        .clone();
    let [regular, selected] = window.with_text_style(Some(refinement), |window| {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        [FontWeight::NORMAL, FontWeight::MEDIUM].map(|weight| {
            let mut font = style.font();
            font.weight = weight;
            let run = TextRun {
                len: label.len(),
                font,
                color: style.color,
                ..TextRun::default()
            };
            window
                .text_system()
                .shape_line(label.clone(), font_size, &[run], None)
                .width()
        })
    });
    Some((regular, selected))
}

#[cfg(test)]
mod tests {
    use super::equal_widths;
    use gpui_kit::px;

    #[test]
    fn indicator_only_springs_when_items_share_a_width() {
        let first = Some((px(14.), px(14.)));
        assert!(equal_widths([first, first].into_iter()));
        assert!(!equal_widths([first, Some((px(14.), px(15.)))].into_iter()));
        assert!(!equal_widths([first, None].into_iter()));
        assert!(!equal_widths(std::iter::empty()));
    }
}
