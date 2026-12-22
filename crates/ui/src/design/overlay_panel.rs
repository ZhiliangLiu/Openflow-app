use std::{cell::Cell, collections::HashMap, rc::Rc};

use gpui_kit::base::{ElementExt as _, FocusTrapElement as _, Side, StyledExt as _, v_flex};
use gpui_kit::component::{Disableable as _, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, EntityId, FocusHandle, Global, GlobalElementId,
    InspectorElementId, InteractiveElement as _, IntoElement, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Position, RenderOnce, SharedString, Style,
    StyleRefinement, Styled, TestSupportExt as _, Window, WindowId, div, px, relative,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation, TypographyRole};

use super::icons::{Concept, concept};
use super::{IconButton, typography};
use crate::motion::{MotionChannel, transition_asymmetric};

type DismissHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Default)]
struct RightDetailOwners(HashMap<WindowId, (EntityId, DismissHandler)>);

impl Global for RightDetailOwners {}

pub(crate) fn claim_right_details(
    owner: EntityId,
    dismiss_previous: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let windows = cx.windows();
    let owners = &mut cx.default_global::<RightDetailOwners>().0;
    owners.retain(|id, _| windows.iter().any(|window| window.window_id() == *id));
    let previous = owners.insert(
        window.window_handle().window_id(),
        (owner, Rc::new(dismiss_previous)),
    );
    if let Some((previous_owner, dismiss)) = previous
        && previous_owner != owner
    {
        dismiss(window, cx);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OverlayHeader {
    #[default]
    Close,
    Title(SharedString),
    None,
}

#[derive(IntoElement)]
pub struct OverlayPanel {
    id: SharedString,
    side: Side,
    width: Pixels,
    present: bool,
    focus: Option<FocusHandle>,
    restore: Option<FocusHandle>,
    on_dismiss: Option<DismissHandler>,
    on_exited: Option<DismissHandler>,
    header: OverlayHeader,
    header_meta: Option<SharedString>,
    header_trailing: Option<AnyElement>,
    elevated: bool,
    padded: bool,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl OverlayPanel {
    pub fn new(id: impl Into<SharedString>, side: Side) -> Self {
        Self {
            id: id.into(),
            side,
            width: px(300.),
            present: true,
            focus: None,
            restore: None,
            on_dismiss: None,
            on_exited: None,
            header: OverlayHeader::default(),
            header_meta: None,
            header_trailing: None,
            elevated: false,
            padded: true,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = width.into();
        self
    }

    pub fn present(mut self, present: bool) -> Self {
        self.present = present;
        self
    }

    pub fn header(mut self, header: OverlayHeader) -> Self {
        self.header = header;
        self
    }

    pub fn header_meta(mut self, meta: impl Into<SharedString>) -> Self {
        self.header_meta = Some(meta.into());
        self
    }

    pub fn header_trailing(mut self, trailing: impl IntoElement) -> Self {
        self.header_trailing = Some(trailing.into_any_element());
        self
    }

    pub fn elevated(mut self, elevated: bool) -> Self {
        self.elevated = elevated;
        self
    }

    pub fn padded(mut self, padded: bool) -> Self {
        self.padded = padded;
        self
    }

    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus = Some(handle);
        self
    }

    pub fn restore_focus(mut self, handle: FocusHandle) -> Self {
        self.restore = Some(handle);
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    pub(crate) fn on_exited(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_exited = Some(Rc::new(handler));
        self
    }
}

impl Styled for OverlayPanel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for OverlayPanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

fn dismiss(
    handler: Option<&DismissHandler>,
    restore: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(handler) = handler {
        handler(window, cx);
    }
    if let Some(restore) = restore {
        restore.focus(window, cx);
    }
}

impl RenderOnce for OverlayPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            side,
            width,
            present,
            focus,
            restore,
            on_dismiss,
            on_exited,
            header,
            header_meta,
            header_trailing,
            elevated,
            padded,
            style,
            children,
        } = self;
        let motion_id = ElementId::from((ElementId::Name(id.clone()), "overlay-panel"));
        let opacity_id = ElementId::from((motion_id.clone(), "opacity"));
        let offset_id = ElementId::from((motion_id.clone(), "offset"));
        let mounted =
            window.use_keyed_state((motion_id.clone(), "mounted"), cx, |_, _| Cell::new(false));
        let exit_notified =
            window.use_keyed_state((motion_id, "exit-notified"), cx, |_, _| Cell::new(!present));
        if !mounted.read(cx).replace(true) && present {
            transition_asymmetric(
                opacity_id.clone(),
                false,
                MotionChannel::Opacity,
                window,
                cx,
            );
            transition_asymmetric(offset_id.clone(), false, MotionChannel::Spatial, window, cx);
        }
        let progress =
            transition_asymmetric(opacity_id, present, MotionChannel::Opacity, window, cx);
        let spatial = transition_asymmetric(offset_id, present, MotionChannel::Spatial, window, cx);
        if !present && progress <= 0. && spatial <= 0. {
            let should_notify = !exit_notified.read(cx).replace(true);
            return div()
                .id(id)
                .when(should_notify, |panel| {
                    panel.when_some(on_exited, |panel, handler| {
                        panel.on_prepaint(move |_, window, cx| {
                            let handler = handler.clone();
                            window.defer(cx, move |window, cx| handler(window, cx));
                        })
                    })
                })
                .into_any_element();
        }
        exit_notified.read(cx).set(false);
        let theme = cx.global::<AppTheme>();
        let panel_padding = theme.style.space.panel_padding;
        let control_gap = theme.style.space.control_gap;
        let section_gap = theme.style.space.section_gap;
        let size = theme.style.default_size;
        let offset = if cx.reduce_motion() {
            px(0.)
        } else {
            theme.style.motion.distance_medium * (1. - spatial)
        };
        let background = if elevated {
            theme.colors.surface.raised
        } else {
            theme.colors.surface.panel
        };
        let shadow = if elevated {
            theme.floating_shadow(Elevation::Popover)
        } else {
            theme.shadow(Elevation::Panel)
        };
        let key_dismiss = on_dismiss.clone();
        let key_restore = restore.clone();
        let click_dismiss = on_dismiss.clone();
        let click_restore = restore.clone();
        let close_dismiss = on_dismiss.clone();
        let close_restore = restore.clone();
        let close = on_dismiss.as_ref().map(|_| {
            IconButton::new(
                format!("{id}-close"),
                concept(Concept::Close),
                t!("design.overlay.close"),
            )
            .disabled(!present)
            .when(present, |button| {
                button.on_click(move |_, window, cx| {
                    dismiss(close_dismiss.as_ref(), close_restore.as_ref(), window, cx);
                })
            })
            .into_any_element()
        });
        let header = match header {
            OverlayHeader::None => None,
            OverlayHeader::Close => close.map(|close| {
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .justify_end()
                    .px(panel_padding)
                    .py(control_gap)
                    .child(close)
                    .into_any_element()
            }),
            OverlayHeader::Title(title) => Some(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap(control_gap)
                            .px(panel_padding)
                            .py(control_gap)
                            .child(
                                h_flex()
                                    .items_center()
                                    .min_w_0()
                                    .gap(control_gap)
                                    .child(
                                        typography(
                                            div().min_w_0().truncate(),
                                            TypographyRole::PanelTitle,
                                            size,
                                            cx,
                                        )
                                        .child(title),
                                    )
                                    .when_some(header_meta, |row, meta| {
                                        row.child(
                                            typography(
                                                div().flex_shrink_0(),
                                                TypographyRole::Metadata,
                                                size,
                                                cx,
                                            )
                                            .text_color(theme.colors.text.muted)
                                            .child(meta),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .flex_shrink_0()
                                    .gap(control_gap)
                                    .children(header_trailing)
                                    .children(close),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(theme.style.border.divider_width)
                            .bg(theme.colors.border.subtle),
                    )
                    .into_any_element(),
            ),
        };
        let body = v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .when(padded, |body| body.p(panel_padding).gap(section_gap))
            .children(children);
        let mut panel = v_flex()
            .id(id.clone())
            .test_support()
            .absolute()
            .top_0()
            .bottom_0()
            .w(width)
            .occlude()
            .bg(background)
            .border_color(theme.colors.border.default)
            .shadow(shadow)
            .opacity(progress)
            .children(header)
            .child(body)
            .when(present, |panel| {
                panel.on_key_down(
                    move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                        if event.keystroke.modifiers.modified() || event.keystroke.key != "escape" {
                            return;
                        }
                        cx.stop_propagation();
                        dismiss(key_dismiss.as_ref(), key_restore.as_ref(), window, cx);
                    },
                )
            })
            .when(!present, |panel| {
                panel.child(div().absolute().inset_0().occlude())
            })
            .when(present, |panel| {
                panel.child(PanelDismissArea {
                    handler: click_dismiss,
                    restore: click_restore,
                })
            });
        panel = match side {
            Side::Left => panel
                .left(px(-f32::from(offset)))
                .border_r(theme.style.border.width),
            Side::Right => panel
                .right(px(-f32::from(offset)))
                .border_l(theme.style.border.width),
        };
        let panel = panel.refine_style(&style);
        match focus {
            Some(focus) if present => panel
                .track_focus(&focus)
                .focus_trap(id.clone(), &focus)
                .into_any_element(),
            Some(focus) => panel.track_focus(&focus).into_any_element(),
            None => panel.into_any_element(),
        }
    }
}

struct PanelDismissArea {
    handler: Option<DismissHandler>,
    restore: Option<FocusHandle>,
}

impl Element for PanelDismissArea {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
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
        style.size.height = relative(1.).into();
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
        let handler = self.handler.clone();
        let restore = self.restore.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx: &mut App| {
            if !phase.bubble()
                || event.button != MouseButton::Left
                || bounds.contains(&event.position)
            {
                return;
            }
            if handler.is_none() && restore.is_none() {
                return;
            }
            dismiss(handler.as_ref(), restore.as_ref(), window, cx);
            cx.stop_propagation();
        });
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::base::Side;
    use gpui_kit::component::Root;
    use gpui_kit::prelude::FluentBuilder as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, SharedString, Styled as _, TestAppContext, TestSupportExt as _,
        VisualTestContext, Window, div, px,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{OverlayHeader, OverlayPanel, claim_right_details};

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BodyPadding {
        Default,
        Off,
    }

    struct Harness {
        trigger: FocusHandle,
        panel: FocusHandle,
        dismissed: Rc<Cell<usize>>,
        header: OverlayHeader,
        body_padding: BodyPadding,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let dismissed = self.dismissed.clone();
            div()
                .size_full()
                .child(
                    div()
                        .id("overlay-trigger")
                        .test_support()
                        .track_focus(&self.trigger)
                        .h(px(20.))
                        .w(px(20.)),
                )
                .child(
                    OverlayPanel::new("details", Side::Right)
                        .width(px(300.))
                        .header(self.header.clone())
                        .when(self.body_padding == BodyPadding::Off, |panel| {
                            panel.padded(false)
                        })
                        .header_meta("Overlay meta")
                        .header_trailing(
                            div()
                                .id("overlay-trailing")
                                .test_support()
                                .w(px(12.))
                                .h(px(12.)),
                        )
                        .focus_handle(self.panel.clone())
                        .restore_focus(self.trigger.clone())
                        .on_dismiss(move |_, _| dismissed.set(dismissed.get() + 1))
                        .child(
                            div()
                                .id("overlay-body-child")
                                .test_support()
                                .w_full()
                                .h(px(20.)),
                        )
                        .child(
                            div()
                                .id("overlay-body-child-2")
                                .test_support()
                                .w_full()
                                .h(px(24.)),
                        )
                        .child(
                            crate::design::action_button("panel-action", true, cx)
                                .label("Panel action"),
                        ),
                )
        }
    }

    fn install_theme(cx: &mut gpui_kit::App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    fn open_panel(
        cx: &mut TestAppContext,
    ) -> (
        &mut VisualTestContext,
        Rc<Cell<usize>>,
        FocusHandle,
        FocusHandle,
    ) {
        open_panel_with_header(cx, OverlayHeader::Close)
    }

    fn open_panel_with_header(
        cx: &mut TestAppContext,
        header: OverlayHeader,
    ) -> (
        &mut VisualTestContext,
        Rc<Cell<usize>>,
        FocusHandle,
        FocusHandle,
    ) {
        open_panel_with_padding(cx, header, BodyPadding::Default)
    }

    fn open_panel_with_padding(
        cx: &mut TestAppContext,
        header: OverlayHeader,
        body_padding: BodyPadding,
    ) -> (
        &mut VisualTestContext,
        Rc<Cell<usize>>,
        FocusHandle,
        FocusHandle,
    ) {
        cx.update(install_theme);
        cx.update(|cx| cx.set_reduce_motion(true));
        let dismissed = Rc::new(Cell::new(0));
        let trigger = cx.update(|cx| cx.focus_handle());
        let panel = cx.update(|cx| cx.focus_handle());
        let (_, window) = cx.add_window_view({
            let trigger = trigger.clone();
            let panel = panel.clone();
            let dismissed = dismissed.clone();
            move |window, cx| {
                let view = cx.new(|_| Harness {
                    trigger,
                    panel,
                    dismissed,
                    header,
                    body_padding,
                });
                Root::new(view, window, cx)
            }
        });
        (window, dismissed, trigger, panel)
    }

    #[gpui_kit::test]
    fn overlay_panel_traps_focus_and_restores_it_on_escape(cx: &mut TestAppContext) {
        let (window, dismissed, trigger, panel) = open_panel(cx);
        window.update(|window, cx| {
            window.render_frame(cx);
            trigger.focus(window, cx);
            panel.focus(window, cx);
            window.render_frame(cx);
            window.press("tab", cx);
            assert!(panel.contains_focused(window, cx));
            window.press("escape", cx);
            assert!(trigger.is_focused(window));
        });
        assert_eq!(dismissed.get(), 1);
    }

    #[gpui_kit::test]
    fn overlay_panel_dismisses_on_an_outside_click(cx: &mut TestAppContext) {
        let (window, dismissed, trigger, _) = open_panel(cx);
        window.update(|window, cx| {
            window.render_frame(cx);
            trigger.focus(window, cx);
            window.click("details", cx);
        });
        assert_eq!(dismissed.get(), 0);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("overlay-trigger", cx);
            assert!(trigger.is_focused(window));
        });
        assert_eq!(dismissed.get(), 1);
    }

    #[gpui_kit::test]
    fn titled_overlay_header_closes_once_from_the_close_button(cx: &mut TestAppContext) {
        let (window, dismissed, trigger, _) =
            open_panel_with_header(cx, OverlayHeader::Title(SharedString::from("Details")));
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("overlay-trailing").is_some());
            trigger.focus(window, cx);
            window.click("details-close", cx);
        });
        assert_eq!(dismissed.get(), 1);
    }

    #[gpui_kit::test]
    fn titled_overlay_header_closes_once_on_escape(cx: &mut TestAppContext) {
        let (window, dismissed, trigger, panel) =
            open_panel_with_header(cx, OverlayHeader::Title(SharedString::from("Details")));
        window.update(|window, cx| {
            window.render_frame(cx);
            trigger.focus(window, cx);
            panel.focus(window, cx);
            window.render_frame(cx);
            window.press("escape", cx);
            assert!(trigger.is_focused(window));
        });
        assert_eq!(dismissed.get(), 1);
    }

    #[gpui_kit::test]
    fn titled_overlay_header_closes_once_on_an_outside_click(cx: &mut TestAppContext) {
        let (window, dismissed, trigger, _) =
            open_panel_with_header(cx, OverlayHeader::Title(SharedString::from("Details")));
        window.update(|window, cx| {
            window.render_frame(cx);
            trigger.focus(window, cx);
            window.click("details", cx);
        });
        assert_eq!(dismissed.get(), 0);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("overlay-trigger", cx);
            assert!(trigger.is_focused(window));
        });
        assert_eq!(dismissed.get(), 1);
    }

    #[gpui_kit::test]
    fn headerless_overlay_panel_renders_no_close_control(cx: &mut TestAppContext) {
        let (window, _, _, _) = open_panel_with_header(cx, OverlayHeader::None);
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("details-close").is_none());
            assert!(window.try_find("overlay-trailing").is_none());
        });
    }

    #[gpui_kit::test]
    fn overlay_panel_body_applies_one_panel_padding(cx: &mut TestAppContext) {
        let (window, _, _, _) = open_panel_with_header(cx, OverlayHeader::None);
        window.update(|window, cx| {
            window.render_frame(cx);
            let panel = window.find("details").bounds();
            let child = window.find("overlay-body-child").bounds();
            let second = window.find("overlay-body-child-2").bounds();
            let theme = cx.global::<AppTheme>();
            let padding = theme.style.space.panel_padding;
            let border = theme.style.border.width;
            assert_eq!(child.left() - panel.left(), padding + border);
            assert_eq!(panel.right() - child.right(), padding);
            assert_eq!(child.top() - panel.top(), padding);
            assert_eq!(second.top() - child.bottom(), theme.style.space.section_gap);
        });
    }

    #[gpui_kit::test]
    fn unpadded_overlay_panel_body_leaves_padding_and_gap_to_the_child(cx: &mut TestAppContext) {
        let (window, _, _, _) = open_panel_with_padding(cx, OverlayHeader::None, BodyPadding::Off);
        window.update(|window, cx| {
            window.render_frame(cx);
            let panel = window.find("details").bounds();
            let child = window.find("overlay-body-child").bounds();
            let second = window.find("overlay-body-child-2").bounds();
            let border = cx.global::<AppTheme>().style.border.width;
            assert_eq!(child.left() - panel.left(), border);
            assert_eq!(panel.right() - child.right(), px(0.));
            assert_eq!(child.top() - panel.top(), px(0.));
            assert_eq!(second.top() - child.bottom(), px(0.));
        });
    }

    #[gpui_kit::test]
    fn claiming_right_details_dismisses_the_previous_panel(cx: &mut TestAppContext) {
        let (window, _, _, _) = open_panel(cx);
        let dismissed = Rc::new(Cell::new(0));
        window.update(|window, cx| {
            let first = cx.new(|_| ());
            let second = cx.new(|_| ());
            let count = dismissed.clone();
            claim_right_details(
                first.entity_id(),
                move |_, _| count.set(count.get() + 1),
                window,
                cx,
            );
            claim_right_details(second.entity_id(), |_, _| {}, window, cx);
            claim_right_details(second.entity_id(), |_, _| {}, window, cx);
        });
        assert_eq!(dismissed.get(), 1);
    }
}
