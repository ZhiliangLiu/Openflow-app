use std::cell::RefCell;
use std::collections::HashMap;

use gpui_kit::base::{Scrollbar, ScrollbarMode, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement as _, IntoElement, LayoutId, ParentElement, Pixels, Position, RenderOnce,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Style, Styled,
    TestSupportExt as _, Window, div, fill, px, relative,
};
use theme::AppTheme;

thread_local! {
    static SCROLL_HANDLES: RefCell<HashMap<SharedString, ScrollHandle>> =
        RefCell::new(HashMap::new());
}

fn scroll_handle(key: &SharedString) -> ScrollHandle {
    SCROLL_HANDLES.with(|handles| {
        if let Some(handle) = handles.borrow().get(key) {
            return handle.clone();
        }
        let handle = ScrollHandle::new();
        handles.borrow_mut().insert(key.clone(), handle.clone());
        handle
    })
}

fn is_scrolled(handle: &ScrollHandle) -> bool {
    f32::from(handle.offset().y) < 0.
}
#[derive(IntoElement)]
pub struct ScrollRegion {
    id: SharedString,
    restore_key: Option<SharedString>,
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
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let handle = self
            .restore_key
            .as_ref()
            .map(scroll_handle)
            .unwrap_or_default();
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
                        div()
                            .id(id)
                            .test_support()
                            .size_full()
                            .w_full()
                            .overflow_y_scroll()
                            .track_scroll(&handle)
                            .child(v_flex().w_full().min_w_0().children(self.children)),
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
    use gpui_kit::{SharedString, point, px};

    use super::{is_scrolled, scroll_handle};

    #[test]
    fn scroll_handle_is_shared_per_restore_key() {
        let key = SharedString::from("scroll-region-shared-key");
        let first = scroll_handle(&key);
        first.set_offset(point(px(0.), px(-120.)));
        let second = scroll_handle(&key);
        assert_eq!(second.offset(), point(px(0.), px(-120.)));
    }

    #[test]
    fn distinct_restore_keys_keep_distinct_offsets() {
        let scrolled = SharedString::from("scroll-region-scrolled-key");
        scroll_handle(&scrolled).set_offset(point(px(0.), px(-80.)));
        let fresh = SharedString::from("scroll-region-fresh-key");
        assert_eq!(scroll_handle(&fresh).offset(), point(px(0.), px(0.)));
    }

    #[test]
    fn a_region_reports_a_hairline_only_after_it_scrolls() {
        let key = SharedString::from("scroll-region-edge-key");
        let handle = scroll_handle(&key);
        handle.set_offset(point(px(0.), px(0.)));
        assert!(!is_scrolled(&handle));
        handle.set_offset(point(px(0.), px(-8.)));
        assert!(is_scrolled(&handle));
    }
}
