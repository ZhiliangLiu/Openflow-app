extern crate gpui_kit as gpui;

use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Canvas, ElementId, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement, Pixels, Point, RenderOnce, ScrollHandle, Size,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point, px,
};
use theme::AppTheme;

use crate::layout::WindowClass;

const COMPACT_COLUMNS: u16 = 2;
const REGULAR_COLUMNS: u16 = 4;
const FEATURE_MAX_ITEMS: usize = 4;
const FEATURE_SPAN: u16 = 2;

#[derive(IntoElement)]
pub struct FeatureRow {
    id: ElementId,
    feature: Option<AnyElement>,
    items: Vec<AnyElement>,
}

impl FeatureRow {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            feature: None,
            items: Vec::new(),
        }
    }

    pub fn feature(mut self, feature: impl IntoElement) -> Self {
        self.feature = Some(feature.into_any_element());
        self
    }

    pub fn items<E: IntoElement>(mut self, items: Vec<E>) -> Self {
        self.items = items
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect();
        self
    }
}

impl RenderOnce for FeatureRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let has_feature = self.feature.is_some();
        let item_count = self.items.len();
        let window_class = WindowClass::from_width(window.viewport_size().width);
        let gutter = {
            let theme = cx.global::<AppTheme>();
            let layout = theme.style.layout;
            if window_class == WindowClass::Compact {
                layout.grid_gutter_compact
            } else {
                layout.grid_gutter
            }
        };
        let grid = resolve_grid(window_class, has_feature, item_count);

        let cells = render_grid(&grid, gutter, self.feature, self.items);

        div()
            .id(self.id)
            .relative()
            .w_full()
            .min_w_0()
            .child(cells)
    }
}

fn render_grid(
    grid: &GridLayout,
    gutter: Pixels,
    feature: Option<AnyElement>,
    items: Vec<AnyElement>,
) -> gpui_kit::Div {
    match grid {
        GridLayout::Featured => div()
            .w_full()
            .min_w_0()
            .grid()
            .grid_cols(REGULAR_COLUMNS)
            .grid_rows(2)
            .gap(gutter)
            .when_some(feature, |grid, feature| {
                grid.child(
                    div()
                        .col_span(FEATURE_SPAN)
                        .row_span(FEATURE_SPAN)
                        .min_w_0()
                        .child(feature),
                )
            })
            .children(
                items
                    .into_iter()
                    .map(|item| div().col_span(1).row_span(1).min_w_0().child(item)),
            ),
        GridLayout::Regular { columns } => div()
            .w_full()
            .min_w_0()
            .grid()
            .grid_cols(*columns)
            .gap(gutter)
            .when_some(feature, |grid, feature| {
                grid.child(div().col_span(1).min_w_0().child(feature))
            })
            .children(
                items
                    .into_iter()
                    .map(|item| div().col_span(1).min_w_0().child(item)),
            ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GridLayout {
    Featured,
    Regular { columns: u16 },
}

fn resolve_grid(window_class: WindowClass, has_feature: bool, item_count: usize) -> GridLayout {
    if window_class == WindowClass::Compact {
        return GridLayout::Regular {
            columns: COMPACT_COLUMNS,
        };
    }
    if has_feature && item_count == 0 {
        return GridLayout::Regular { columns: 1 };
    }
    if has_feature && item_count <= FEATURE_MAX_ITEMS {
        return GridLayout::Featured;
    }
    let total = item_count + usize::from(has_feature);
    let columns = total.clamp(COMPACT_COLUMNS as usize, REGULAR_COLUMNS as usize) as u16;
    GridLayout::Regular { columns }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CellSpan {
    feature: bool,
    columns: u16,
    rows: u16,
}

#[cfg(test)]
fn cell_spans(grid: &GridLayout, has_feature: bool, item_count: usize) -> Vec<CellSpan> {
    let mut spans = Vec::with_capacity(item_count + if has_feature { 1 } else { 0 });
    if has_feature {
        let (columns, rows) = match grid {
            GridLayout::Featured => (FEATURE_SPAN, FEATURE_SPAN),
            GridLayout::Regular { .. } => (1, 1),
        };
        spans.push(CellSpan {
            feature: true,
            columns,
            rows,
        });
    }
    for _ in 0..item_count {
        spans.push(CellSpan {
            feature: false,
            columns: 1,
            rows: 1,
        });
    }
    spans
}

#[derive(IntoElement)]
pub struct HorizontalScroller {
    id: ElementId,
    item_width: Option<Pixels>,
    fade_color: Option<Hsla>,
    children: Vec<AnyElement>,
}

impl HorizontalScroller {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            item_width: None,
            fade_color: None,
            children: Vec::new(),
        }
    }

    pub fn item_width(mut self, width: Pixels) -> Self {
        self.item_width = Some(width);
        self
    }

    pub fn fade_color(mut self, color: Hsla) -> Self {
        self.fade_color = Some(color);
        self
    }
}

impl ParentElement for HorizontalScroller {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for HorizontalScroller {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (item_width, gutter, fade_color, fade_width) = {
            let theme = cx.global::<AppTheme>();
            let layout = theme.style.layout;
            let window_class = WindowClass::from_width(window.viewport_size().width);
            (
                self.item_width.unwrap_or(layout.activity_width),
                if window_class == WindowClass::Compact {
                    layout.grid_gutter_compact
                } else {
                    layout.grid_gutter
                },
                scroller_fade_color(self.fade_color, theme.colors.surface.canvas),
                layout.overlay_edge_margin,
            )
        };
        let focus = window
            .use_keyed_state(
                ElementId::NamedChild(Arc::new(self.id.clone()), "focus".into()),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .to_owned();
        let scroll = window
            .use_keyed_state(
                ElementId::NamedChild(Arc::new(self.id.clone()), "scroll".into()),
                cx,
                |_, _| ScrollHandle::new(),
            )
            .read(cx)
            .to_owned();
        let stride = item_width + gutter;
        let keys_focus = focus.clone();
        let keys_scroll = scroll.clone();

        let viewport = div()
            .id(ElementId::NamedChild(
                Arc::new(self.id.clone()),
                "viewport".into(),
            ))
            .w_full()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .track_focus(&focus)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if !keys_focus.is_focused(window) || event.keystroke.modifiers.modified() {
                    return;
                }
                let direction = match event.keystroke.key.as_str() {
                    "left" => -1.0,
                    "right" => 1.0,
                    _ => return,
                };
                let offset = keys_scroll.offset();
                let max = keys_scroll.max_offset();
                let next = step_offset(offset.x, max.x, stride, direction);
                if next == offset.x {
                    return;
                }
                keys_scroll.set_offset(point(next, offset.y));
                window.refresh();
                cx.stop_propagation();
            })
            .flex()
            .gap(gutter)
            .children(
                self.children
                    .into_iter()
                    .map(move |child| div().flex_shrink_0().w(item_width).min_w_0().child(child)),
            );

        div()
            .relative()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .child(viewport)
            .child(edge_fade(
                FadeSide::Start,
                fade_width,
                fade_color,
                scroll.clone(),
            ))
            .child(edge_fade(FadeSide::End, fade_width, fade_color, scroll))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FadeSide {
    Start,
    End,
}

fn scroller_fade_color(configured: Option<Hsla>, default: Hsla) -> Hsla {
    configured.unwrap_or(default)
}

fn edge_fade(side: FadeSide, width: Pixels, color: Hsla, scroll: ScrollHandle) -> Canvas<()> {
    canvas(
        |_bounds, _window, _cx| (),
        move |bounds, _, window, _cx| {
            let offset = scroll.offset();
            let max = scroll.max_offset();
            let fades = edge_fades(offset, max);
            let visible = match side {
                FadeSide::Start => fades.start,
                FadeSide::End => fades.end,
            };
            if !visible || bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                return;
            }
            let viewport_width = scroll.bounds().size.width;
            let limit = if fades.start && fades.end {
                viewport_width / 2.0
            } else {
                bounds.size.width
            };
            let fade = width.min(bounds.size.width).min(limit);
            let strips = fade / px(1.);
            let strips = strips as usize;
            if strips == 0 {
                return;
            }
            let strip_width = fade / strips as f32;
            for index in 0..strips {
                let midpoint = (index as f32 + 0.5) / strips as f32;
                let alpha = 1.0 - midpoint;
                if alpha <= 0.0 {
                    continue;
                }
                let x = match side {
                    FadeSide::Start => bounds.origin.x + strip_width * index as f32,
                    FadeSide::End => {
                        bounds.origin.x + bounds.size.width - strip_width * (index + 1) as f32
                    }
                };
                let origin = point(x, bounds.origin.y);
                window.paint_quad(fill(
                    Bounds::new(origin, Size::new(strip_width, bounds.size.height)),
                    color.opacity(alpha),
                ));
            }
        },
    )
    .absolute()
    .top_0()
    .h_full()
    .w(width)
    .map(move |element| match side {
        FadeSide::Start => element.left_0(),
        FadeSide::End => element.right_0(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EdgeFades {
    start: bool,
    end: bool,
}

fn edge_fades(offset: Point<Pixels>, max: Point<Pixels>) -> EdgeFades {
    let scrollable = max.x > px(0.);
    EdgeFades {
        start: scrollable && offset.x < px(0.),
        end: scrollable && offset.x > -max.x,
    }
}

fn step_offset(current: Pixels, max: Pixels, stride: Pixels, direction: f32) -> Pixels {
    if max <= px(0.) {
        return px(0.);
    }
    (current - stride * direction).clamp(-max, px(0.))
}

#[cfg(test)]
mod tests {
    use super::{
        FeatureRow, GridLayout, cell_spans, edge_fades, resolve_grid, scroller_fade_color,
        step_offset,
    };
    use crate::layout::WindowClass;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, TestSupportExt as _, Window, div, point, px, size,
    };
    use theme::{ThemePreference, ThemeRegistry};

    #[test]
    fn compact_uses_equal_spans_in_order() {
        let grid = resolve_grid(WindowClass::Compact, true, 3);
        assert_eq!(grid, GridLayout::Regular { columns: 2 });
        let spans = cell_spans(&grid, true, 3);
        assert_eq!(spans.len(), 4);
        assert!(spans[0].feature);
        assert!(spans[1..].iter().all(|span| !span.feature));
        assert!(spans.iter().all(|span| span.columns == 1 && span.rows == 1));
    }

    #[test]
    fn featured_rows_do_not_depend_on_a_width_threshold() {
        let featured = resolve_grid(WindowClass::Regular, true, 2);
        assert_eq!(featured, GridLayout::Featured);
        let spans = cell_spans(&featured, true, 2);
        assert_eq!(spans.len(), 3);
        assert!(spans[0].feature);
        assert_eq!(spans[0].columns, 2);
        assert_eq!(spans[0].rows, 2);
        assert!(spans[1..].iter().all(|span| !span.feature));

        assert_eq!(
            resolve_grid(WindowClass::Regular, true, 4),
            GridLayout::Featured
        );
        let extras = resolve_grid(WindowClass::Regular, true, 5);
        assert_eq!(extras, GridLayout::Regular { columns: 4 });
        assert_eq!(cell_spans(&extras, true, 5).len(), 6);
        assert_eq!(
            resolve_grid(WindowClass::Regular, false, 2),
            GridLayout::Regular { columns: 2 }
        );
    }

    struct FeatureRowHost;

    impl Render for FeatureRowHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            FeatureRow::new("home-continue-creating")
                .feature(
                    div()
                        .id("feature-card")
                        .test_support()
                        .w_full()
                        .h(px(120.)),
                )
                .items(vec![
                    div()
                        .id("small-card-0")
                        .test_support()
                        .w_full()
                        .h(px(56.)),
                    div()
                        .id("small-card-1")
                        .test_support()
                        .w_full()
                        .h(px(56.)),
                ])
        }
    }

    #[gpui_kit::test]
    fn home_continue_creating_renders_a_feature_card_and_small_cards_at_1280(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
            theme::install(theme, cx);
        });
        let (_, window) = cx.add_window_view(|window, _| {
            window.resize(size(px(1280.), px(800.)));
            FeatureRowHost
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let feature = window.find("feature-card").bounds();
            let first = window.find("small-card-0").bounds();
            let second = window.find("small-card-1").bounds();
            assert!(feature.size.width > first.size.width);
            assert_eq!(first.origin.y, second.origin.y);
            assert!(first.origin.x > feature.origin.x + feature.size.width);
        });
    }

    #[test]
    fn scroller_keyboard_offset_clamps_at_both_ends() {
        let max = px(300.);
        let stride = px(100.);
        assert_eq!(step_offset(px(0.), max, stride, 1.0), px(-100.));
        assert_eq!(step_offset(px(-100.), max, stride, 1.0), px(-200.));
        assert_eq!(step_offset(px(-250.), max, stride, 1.0), px(-300.));
        assert_eq!(step_offset(px(-300.), max, stride, -1.0), px(-200.));
        assert_eq!(step_offset(px(-100.), max, stride, -1.0), px(0.));
        assert_eq!(step_offset(px(0.), max, stride, -1.0), px(0.));
        assert_eq!(step_offset(px(0.), px(0.), stride, 1.0), px(0.));
    }

    #[test]
    fn horizontal_scroller_keeps_canvas_fades_unless_overridden() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        assert_eq!(
            scroller_fade_color(None, theme.colors.surface.canvas),
            theme.colors.surface.canvas
        );
        assert_eq!(
            scroller_fade_color(
                Some(theme.colors.accent.default),
                theme.colors.surface.canvas
            ),
            theme.colors.accent.default
        );
    }

    #[test]
    fn edge_fades_match_remaining_scroll_range() {
        let max = point(px(300.), px(0.));
        assert_eq!(
            edge_fades(point(px(0.), px(0.)), max),
            super::EdgeFades {
                start: false,
                end: true
            }
        );
        assert_eq!(
            edge_fades(point(px(-150.), px(0.)), max),
            super::EdgeFades {
                start: true,
                end: true
            }
        );
        assert_eq!(
            edge_fades(point(px(-300.), px(0.)), max),
            super::EdgeFades {
                start: true,
                end: false
            }
        );
        assert_eq!(
            edge_fades(point(px(0.), px(0.)), point(px(0.), px(0.))),
            super::EdgeFades {
                start: false,
                end: false
            }
        );
    }
}
