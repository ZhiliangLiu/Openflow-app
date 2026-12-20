use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Sizable, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, TextRun, Toggled, Window, div,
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
    full_width: bool,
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
            full_width: false,
            on_change: None,
        }
    }

    pub fn item(mut self, item: SegmentedItem<T>) -> Self {
        self.items.push(item);
        self
    }

    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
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
        let full_width = self.full_width;
        let glyph_widths: Vec<_> = self
            .items
            .iter()
            .map(|item| item_glyph_width(item, size, window, cx))
            .collect();
        let index = self
            .items
            .iter()
            .position(|item| item.value == self.selected);
        let equal = equal_widths(glyph_widths.iter().copied());
        let share_width = full_width || equal;
        let border = theme.style.border.width;
        let inset = border * 2.;
        let gap = border * 2.;
        let item_height = scaled(metrics.tab_height, cx);
        let padding_x = scaled(metrics.input_padding_x, cx);
        let selected_outline = selected_surface_border(&theme);
        let track_height = item_height + (inset + border) * 2.;
        let measurement = window
            .use_keyed_state(
                (self.id.clone(), "slot-width"),
                cx,
                |_, _| Rc::new(RefCell::new(None::<Pixels>)),
            )
            .read(cx)
            .clone();
        let measured_width = *measurement.borrow();
        let indicator = index
            .filter(|_| share_width && count > 0)
            .and_then(|index| {
                let width = measured_width?;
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
                let slot_width = (width + gap) / count as f32;
                Some((
                    position.clamp(0., (count - 1) as f32),
                    slot_width,
                    (slot_width - gap).max(Pixels::ZERO),
                ))
            });
        let selection = self.selected.clone();
        let disabled = self.disabled;
        let handler = self.on_change.clone();
        let track = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .h(track_height)
            .p(inset)
            .bg(theme.colors.surface.sunken)
            .rounded(theme.style.radius.md)
            .border(border)
            .border_color(theme.border_hairline())
            .cursor_default()
            .when(full_width, |track| track.w_full())
            .when(!full_width, |track| track.flex_shrink_0());
        let mut content = div()
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(gap)
            .on_prepaint(move |bounds, window, _| {
                let width = bounds.size.width;
                let changed = {
                    let mut current = measurement.borrow_mut();
                    if *current == Some(width) {
                        false
                    } else {
                        *current = Some(width);
                        true
                    }
                };
                if changed {
                    let view = window.current_view();
                    window.on_next_frame(move |_, cx| cx.notify(view));
                }
            });
        if let Some((position, slot_width, width)) = indicator {
            content = content.child(
                div()
                    .id(indicator_id(&self.id))
                    .test_support()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(slot_width * position)
                    .w(width)
                    .child(
                        div()
                            .size_full()
                            .rounded(theme.style.radius.sm)
                            .bg(selected_fill)
                            .border(selected_surface_border(&theme))
                            .border_color(theme.border_hairline())
                            .shadow(theme.shadow(Elevation::Control)),
                    ),
            );
        }
        let control_id = &self.id;
        let segments: Vec<_> = self
            .items
            .into_iter()
            .zip(glyph_widths)
            .map(|(item, glyph_width)| {
                let selected = item.value == selection;
                let id = item.id.unwrap_or_else(|| item.label.clone().into());
                let focus_key = ElementId::Name(format!("{control_id}-{id}-focus").into());
                let focus = window
                    .use_keyed_state(focus_key, cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone()
                    .tab_stop(!disabled);
                let handler = handler.clone();
                let value = item.value;
                let label = item.label;
                let selected_border = selected && !share_width;
                let horizontal_padding = if selected_border {
                    (padding_x - selected_outline).max(Pixels::ZERO)
                } else {
                    padding_x
                };
                let minimum_width = (!share_width)
                    .then_some(glyph_width)
                    .flatten()
                    .map(|(regular, medium)| regular.max(medium) + padding_x * 2.);
                let mut segment = div()
                    .id(id)
                    .test_support()
                    .track_focus(&focus)
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(theme.style.space.control_gap)
                    .h_full()
                    .min_w_0()
                    .px(horizontal_padding)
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
                    .when(share_width, |segment| segment.flex_1())
                    .when_some(minimum_width, |segment, minimum| segment.min_w(minimum));
                if selected {
                    segment = segment.text_color(theme.colors.text.primary);
                    if selected_border {
                        segment = segment
                            .bg(selected_fill)
                            .border(selected_outline)
                            .border_color(theme.border_hairline())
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
        content = content.children(segments);
        track
            .child(content)
            .when(disabled, |track| {
                track.opacity(theme.style.disabled_opacity())
            })
            .test_support()
    }
}

fn selected_surface_border(theme: &AppTheme) -> Pixels {
    theme.style.border.control_width
}

fn indicator_id(control_id: &ElementId) -> ElementId {
    ElementId::NamedChild(Arc::new(control_id.clone()), "indicator".into())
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
    extern crate gpui_kit as gpui;

    use super::{
        SegmentedControl, SegmentedItem, equal_widths, indicator_id, selected_surface_border,
    };
    use gpui_kit::component::{Icon, IconName, Size, h_flex, v_flex};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, ElementId, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, px,
    };
    use theme::{AppTheme, StyleTheme, ThemePreference, ThemeRegistry};

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn styled_theme(style: StyleTheme) -> AppTheme {
        let mut preference = ThemePreference::default();
        preference.style = style;
        ThemeRegistry::with_builtins().resolve(&preference, None)
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(theme(), cx);
    }

    struct SegmentedHost;

    impl Render for SegmentedHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .gap_4()
                .child(
                    h_flex().w(px(320.)).child(
                        SegmentedControl::new("segmented-full", 1)
                            .full_width(true)
                            .item(SegmentedItem::text(0, "Short").id("full-one"))
                            .item(SegmentedItem::text(1, "A much longer label").id("full-two")),
                    ),
                )
                .child(
                    h_flex().w(px(320.)).child(
                        SegmentedControl::new("segmented-fit", 0)
                            .item(SegmentedItem::text(0, "Short").id("fit-one"))
                            .item(SegmentedItem::text(1, "A much longer label").id("fit-two")),
                    ),
                )
                .child(
                    SegmentedControl::new("segmented-equal", 0)
                        .item(
                            SegmentedItem::icon(0, Icon::new(IconName::Check), "Same")
                                .id("equal-one"),
                        )
                        .item(
                            SegmentedItem::icon(1, Icon::new(IconName::Check), "Same")
                                .id("equal-two"),
                        ),
                )
                .child(
                    SegmentedControl::new("segmented-unequal", 0)
                        .item(SegmentedItem::text(0, "Short").id("unequal-one"))
                        .item(SegmentedItem::text(1, "A much longer label").id("unequal-two")),
                )
        }
    }

    #[test]
    fn indicator_only_springs_when_items_share_a_width() {
        let first = Some((px(14.), px(14.)));
        assert!(equal_widths([first, first].into_iter()));
        assert!(!equal_widths([first, Some((px(14.), px(15.)))].into_iter()));
        assert!(!equal_widths([first, None].into_iter()));
        assert!(!equal_widths(std::iter::empty()));
    }

    #[test]
    fn selected_surface_outline_follows_the_style_border() {
        assert_eq!(selected_surface_border(&theme()), px(1.));
        assert_eq!(
            selected_surface_border(&styled_theme(StyleTheme::Tactile)),
            px(0.)
        );
    }

    #[gpui_kit::test]
    fn equal_and_unequal_segments_keep_the_track_inset(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let inset = theme().style.border.width + px(2.);
        let (_, window) = cx.add_window_view(|_, _| SegmentedHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            for (track_id, segment_id) in [
                ("segmented-equal", "equal-one"),
                ("segmented-unequal", "unequal-one"),
            ] {
                let track = window.find(track_id).bounds();
                let segment = window.find(segment_id).bounds();
                assert_eq!(segment.origin.x - track.origin.x, inset);
                assert_eq!(segment.origin.y - track.origin.y, inset);
            }
        });
    }

    #[gpui_kit::test]
    fn track_height_and_item_gap_use_the_border_tokens(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let theme = theme();
        let gap = theme.style.border.width * 2.;
        let track_height = theme.style.size_metrics(Size::Medium).tab_height
            + (theme.style.border.width * 2. + theme.style.border.width) * 2.;
        let (_, window) = cx.add_window_view(|_, _| SegmentedHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            let equal_track = window.find("segmented-equal").bounds();
            let equal_first = window.find("equal-one").bounds();
            let equal_second = window.find("equal-two").bounds();
            let fit_track = window.find("segmented-fit").bounds();
            let fit_first = window.find("fit-one").bounds();
            let fit_second = window.find("fit-two").bounds();
            assert_eq!(equal_track.size.height, track_height);
            assert_eq!(fit_track.size.height, track_height);
            assert_eq!(equal_second.origin.x - equal_first.right(), gap);
            assert_eq!(fit_second.origin.x - fit_first.right(), gap);
        });
    }

    #[gpui_kit::test]
    fn full_width_tracks_fill_the_parent_and_share_the_indicator(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| SegmentedHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let full_track = window.find("segmented-full").bounds();
            let first = window.find("full-one").bounds();
            let second = window.find("full-two").bounds();
            let indicator = window
                .find(indicator_id(&ElementId::Name("segmented-full".into())))
                .bounds();
            assert_eq!(full_track.size.width, px(320.));
            let gap = theme().style.border.width * 2.;
            assert_eq!(second.origin.x - first.right(), gap);
            let share = first.size.width / px(1.);
            assert!(share > 100.);
            assert_eq!(indicator.origin.x, second.origin.x);
            assert_eq!(indicator.size.width, second.size.width);
        });
    }

    #[gpui_kit::test]
    fn fit_content_tracks_keep_natural_item_widths(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| SegmentedHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            let fit_track = window.find("segmented-fit").bounds();
            let first = window.find("fit-one").bounds();
            let second = window.find("fit-two").bounds();
            assert!(fit_track.size.width < px(320.));
            let item_gap = first.size.width - second.size.width;
            assert!((item_gap / px(1.)).abs() > 1.);
            assert!(
                window
                    .try_find(indicator_id(&ElementId::Name("segmented-fit".into())))
                    .is_none()
            );
        });
    }
}
