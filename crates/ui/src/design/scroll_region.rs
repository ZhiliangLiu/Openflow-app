#[cfg(test)]
use std::cell::RefCell;
#[cfg(test)]
use std::collections::HashMap;

use gpui_kit::base::{Scrollbar, ScrollbarMode, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement as _, IntoElement, LayoutId, ParentElement, Pixels, Position, RenderOnce,
    ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement as _, Style, Styled,
    TestSupportExt as _, Window, div, fill, px, relative,
};
use theme::AppTheme;

pub fn persistent_scroll_handle(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> ScrollHandle {
    window
        .use_keyed_state(id, cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone()
}

#[cfg(test)]
thread_local! {
    static TEST_SCROLL_HANDLES: RefCell<HashMap<(u64, SharedString), ScrollHandle>> =
        RefCell::new(HashMap::new());
}

#[cfg(test)]
fn scroll_handle(key: &SharedString, window: &Window) -> ScrollHandle {
    let window_id = window.window_handle().window_id().as_u64();
    TEST_SCROLL_HANDLES.with(|handles| {
        handles
            .borrow_mut()
            .entry((window_id, key.clone()))
            .or_insert_with(ScrollHandle::new)
            .clone()
    })
}

fn restore_scroll_handle(
    key: &SharedString,
    window: &mut Window,
    cx: &mut App,
) -> ScrollHandle {
    #[cfg(test)]
    {
        let _ = cx;
        scroll_handle(key, window)
    }
    #[cfg(not(test))]
    {
        persistent_scroll_handle(
            ElementId::from(format!("scroll-region-restore-{key}")),
            window,
            cx,
        )
    }
}

pub fn contain_vertical_scroll(
    handle: &ScrollHandle,
    event: &ScrollEvent,
    window: &Window,
    cx: &mut App,
) {
    let delta = event.delta.pixel_delta(window.line_height());
    let vertical = delta.y.abs() >= delta.x.abs() && delta.y != px(0.);
    let overflows = handle.max_offset().y > px(0.);
    if vertical && overflows {
        cx.stop_propagation();
    }
}

fn is_scrolled(handle: &ScrollHandle) -> bool {
    f32::from(handle.offset().y) < 0.
}

#[derive(IntoElement)]
pub struct ScrollRegion {
    id: SharedString,
    restore_key: Option<SharedString>,
    scroll_handle: Option<ScrollHandle>,
    header_edge: bool,
    footer_edge: bool,
    scrollbar: bool,
    children: Vec<AnyElement>,
}

impl ScrollRegion {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            restore_key: None,
            scroll_handle: None,
            header_edge: false,
            footer_edge: false,
            scrollbar: false,
            children: Vec::new(),
        }
    }

    pub fn restore_key(mut self, key: impl Into<SharedString>) -> Self {
        self.restore_key = Some(key.into());
        self
    }

    pub fn scroll_handle(mut self, handle: ScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }

    pub fn header_edge(mut self, header_edge: bool) -> Self {
        self.header_edge = header_edge;
        self
    }

    pub fn footer_edge(mut self, footer_edge: bool) -> Self {
        self.footer_edge = footer_edge;
        self
    }

    pub fn scrollbar(mut self, scrollbar: bool) -> Self {
        self.scrollbar = scrollbar;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl ParentElement for ScrollRegion {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ScrollRegion {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = match self.scroll_handle {
            Some(handle) => handle,
            None => match self.restore_key.as_ref() {
                Some(key) => restore_scroll_handle(key, window, cx),
                None => persistent_scroll_handle(
                    ElementId::from(format!("{}-scroll-handle", self.id)),
                    window,
                    cx,
                ),
            },
        };
        let theme = cx.global::<AppTheme>();
        let id = self.id;
        let edge_id = self
            .header_edge
            .then(|| ElementId::from(format!("{id}-header-edge")));
        let scrollbar_id = self.scrollbar.then(|| ElementId::from(format!("{id}-bar")));
        let hairline = theme.style.border.width;
        v_flex()
            .relative()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        v_flex()
                            .id(id)
                            .test_support()
                            .size_full()
                            .w_full()
                            .min_w_0()
                            .overflow_y_scroll()
                            .track_scroll(&handle)
                            .on_scroll({
                                let handle = handle.clone();
                                move |event, window, cx| {
                                    contain_vertical_scroll(&handle, event, window, cx)
                                }
                            })
                            .children(self.children.into_iter().map(|child| {
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .flex_shrink_0()
                                    .child(child)
                                    .into_any_element()
                            })),
                    )
                    .when_some(scrollbar_id, |viewport, scrollbar_id| {
                        viewport.child(
                            Scrollbar::vertical(&handle)
                                .id(scrollbar_id)
                                .mode(ScrollbarMode::Hover),
                        )
                    }),
            )
            .when(self.footer_edge, |region| {
                region.child(
                    div()
                        .w_full()
                        .h(theme.style.border.divider_width)
                        .bg(theme.colors.border.subtle),
                )
            })
            .when_some(edge_id, |region, edge_id| {
                region.child(ScrollEdge {
                    id: edge_id,
                    handle: handle.clone(),
                    height: hairline,
                    color: theme.border_hairline(),
                })
            })
    }
}

struct ScrollEdge {
    id: ElementId,
    handle: ScrollHandle,
    height: Pixels,
    color: Hsla,
}

impl Element for ScrollEdge {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size.width = relative(1.).into();
        style.size.height = self.height.into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        if is_scrolled(&self.handle) {
            window.paint_quad(fill(bounds, self.color));
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, ElementId, InteractiveElement as _, IntoElement, Modifiers,
        ParentElement as _, Pixels, Render, ScrollDelta, ScrollEvent, ScrollHandle,
        SharedString, Styled as _, TestAppContext, TestSupportExt as _, VisualTestContext,
        Window, div, point, px,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{ScrollRegion, is_scrolled, scroll_handle};

    fn restore_handle(key: &str, window: &Window, _cx: &mut App) -> ScrollHandle {
        scroll_handle(&SharedString::from(key), window)
    }

    #[gpui_kit::test]
    fn scroll_handle_is_shared_per_restore_key_within_window_and_isolated_across_windows(
        cx: &mut TestAppContext,
    ) {
        cx.update(install_theme);
        let first_window = cx.add_window(|_, _| NestedRegionsHost { short_inner: false });
        let second_window = cx.add_window(|_, _| NestedRegionsHost { short_inner: false });
        let key = SharedString::from("scroll-region-shared-key");
        first_window
            .update(cx, |_, window, cx| {
                let first = restore_handle(&key, window, cx);
                first.set_offset(point(px(0.), px(-120.)));
                let second = restore_handle(&key, window, cx);
                assert_eq!(second.offset(), point(px(0.), px(-120.)));
            })
            .expect("first window update");
        second_window
            .update(cx, |_, window, cx| {
                let other_window_handle = restore_handle(&key, window, cx);
                assert_eq!(other_window_handle.offset(), point(px(0.), px(0.)));
            })
            .expect("second window update");
    }

    #[gpui_kit::test]
    fn distinct_restore_keys_keep_distinct_offsets(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| NestedRegionsHost { short_inner: false });
        window.update(|window, cx| {
            let scrolled = SharedString::from("scroll-region-scrolled-key");
            restore_handle(&scrolled, window, cx).set_offset(point(px(0.), px(-80.)));
            let fresh = SharedString::from("scroll-region-fresh-key");
            assert_eq!(
                restore_handle(&fresh, window, cx).offset(),
                point(px(0.), px(0.))
            );
        });
    }

    #[test]
    fn a_region_reports_a_hairline_only_after_it_scrolls() {
        let handle = ScrollHandle::new();
        handle.set_offset(point(px(0.), px(0.)));
        assert!(!is_scrolled(&handle));
        handle.set_offset(point(px(0.), px(-8.)));
        assert!(is_scrolled(&handle));
    }

    struct ScrollTargetHost {
        handle: ScrollHandle,
        rows: usize,
    }

    impl Render for ScrollTargetHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                ScrollRegion::new("target-region")
                    .scroll_handle(self.handle.clone())
                    .children((0..self.rows).map(|index| {
                        div()
                            .id(ElementId::Name(format!("target-row-{index}").into()))
                            .test_support()
                            .w_full()
                            .h(px(120.))
                            .into_any_element()
                    })),
            )
        }
    }

    #[gpui_kit::test]
    fn caller_owned_scroll_handle_scrolls_to_a_child_row(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let handle = ScrollHandle::new();
        let (host, mut window) = cx.add_window_view(|_, _| ScrollTargetHost {
            handle: handle.clone(),
            rows: 12,
        });
        settle(&mut window);
        assert_eq!(handle.offset().y, px(0.));
        window.update(|_, cx| {
            host.update(cx, |host, cx| {
                host.handle.scroll_to_item(11);
                cx.notify();
            });
        });
        settle(&mut window);
        assert!(handle.offset().y < px(0.));
    }

    struct NestedRegionsHost {
        short_inner: bool,
    }

    impl Render for NestedRegionsHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let inner_height = if self.short_inner { px(40.) } else { px(600.) };
            div().size_full().child(
                ScrollRegion::new("outer-region")
                    .restore_key("nested-outer-region")
                    .child(
                        div().w_full().h(px(120.)).child(
                            ScrollRegion::new("inner-region").child(
                                div()
                                    .id("inner-content")
                                    .test_support()
                                    .w_full()
                                    .h(inner_height),
                            ),
                        ),
                    )
                    .child(div().w_full().h(px(1200.))),
            )
        }
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    fn settle(window: &mut VisualTestContext) {
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
    }

    fn scroll_region(window: &mut VisualTestContext, region: &'static str, delta_y: Pixels) {
        let bounds = window.update(|window, _| window.find(region).bounds());
        window.simulate_event(ScrollEvent {
            position: bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.), delta_y)),
            modifiers: Modifiers::default(),
            ..Default::default()
        });
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
    }

    #[gpui_kit::test]
    fn overflowing_inner_region_contains_vertical_scroll(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| NestedRegionsHost { short_inner: false });
        settle(window);
        let outer = window.update(|window, cx| {
            restore_handle("nested-outer-region", window, cx)
        });
        let before = window.update(|window, _| window.find("inner-content").bounds().top());

        scroll_region(window, "inner-region", px(-120.));
        let after = window.update(|window, _| window.find("inner-content").bounds().top());
        assert!(after < before, "the inner region scrolled inside itself");
        settle(window);
        let redrawn = window.update(|window, _| window.find("inner-content").bounds().top());
        assert_eq!(
            redrawn, after,
            "a region without a restore key keeps its scroll offset across renders"
        );
        assert_eq!(
            outer.offset(),
            point(px(0.), px(0.)),
            "the outer region must not scroll with the inner one"
        );

        scroll_region(window, "inner-region", px(-10000.));
        scroll_region(window, "inner-region", px(-600.));
        assert_eq!(
            outer.offset(),
            point(px(0.), px(0.)),
            "momentum at the inner region bottom stays out of the outer region"
        );
    }

    #[gpui_kit::test]
    fn short_inner_region_passes_vertical_scroll_to_the_outer_region(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| NestedRegionsHost { short_inner: true });
        settle(window);
        let outer = window.update(|window, cx| {
            restore_handle("nested-outer-region", window, cx)
        });

        scroll_region(window, "inner-region", px(-120.));
        assert!(
            outer.offset().y < px(0.),
            "the outer region receives the scroll"
        );
    }
}
