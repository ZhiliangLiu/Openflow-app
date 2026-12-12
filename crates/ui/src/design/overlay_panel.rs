use std::{cell::Cell, collections::HashMap, rc::Rc};

use gpui_kit::base::{ElementExt as _, FocusTrapElement as _, Side, StyledExt as _, v_flex};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, EntityId, FocusHandle, Global, GlobalElementId,
    InspectorElementId, InteractiveElement as _, IntoElement, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Position, RenderOnce, SharedString, Style,
    StyleRefinement, Styled, TestSupportExt as _, Window, WindowId, div, px, relative,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation};

use super::icon_button;
use super::icons::{Concept, concept};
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
        let id = self.id;
        let side = self.side;
        let present = self.present;
        let focus = self.focus;
        let restore = self.restore;
        let on_dismiss = self.on_dismiss;
        let motion_id = ElementId::from((ElementId::Name(id.clone()), "overlay-panel"));
        let opacity_id = ElementId::from((motion_id.clone(), "opacity"));
        let offset_id = ElementId::from((motion_id.clone(), "offset"));
        let mounted = window.use_keyed_state((motion_id, "mounted"), cx, |_, _| Cell::new(false));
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
            return div()
                .id(id)
                .when_some(self.on_exited, |panel, handler| {
                    panel.on_prepaint(move |_, window, cx| {
                        let handler = handler.clone();
                        window.defer(cx, move |window, cx| handler(window, cx));
                    })
                })
                .into_any_element();
        }
        let theme = cx.global::<AppTheme>();
        let offset = if cx.reduce_motion() {
            px(0.)
        } else {
            theme.style.motion.distance_medium * (1. - spatial)
        };
        let key_dismiss = on_dismiss.clone();
        let key_restore = restore.clone();
        let click_dismiss = on_dismiss.clone();
        let click_restore = restore.clone();
        let close_dismiss = on_dismiss.clone();
        let close_restore = restore.clone();
        let mut panel = v_flex()
            .id(id.clone())
            .test_support()
            .absolute()
            .top_0()
            .bottom_0()
            .w(self.width)
            .occlude()
            .bg(theme.colors.surface.panel)
            .border_color(theme.colors.border.default)
            .shadow(theme.floating_shadow(Elevation::Popover))
            .p(theme.style.space.panel_padding)
            .gap(theme.style.space.section_gap)
            .opacity(progress)
            .when_some(on_dismiss.as_ref(), |panel, _| {
                panel.child(
                    h_flex().w_full().justify_end().child(
                        icon_button(
                            format!("{id}-close"),
                            concept(Concept::Close),
                            t!("design.overlay.close"),
                            present,
                            cx,
                        )
                        .when(present, |button| {
                            button.on_click(move |_, window, cx| {
                                dismiss(close_dismiss.as_ref(), close_restore.as_ref(), window, cx);
                            })
                        }),
                    ),
                )
            })
            .when(present, |panel| {
                panel.on_key_down(
                    move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                        if event.keystroke.key != "escape" {
                            return;
                        }
                        cx.stop_propagation();
                        dismiss(key_dismiss.as_ref(), key_restore.as_ref(), window, cx);
                    },
                )
            })
            .children(self.children)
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
        let panel = panel.refine_style(&self.style);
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
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Styled as _, TestAppContext, TestSupportExt as _,
        VisualTestContext, Window, div, px,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{OverlayPanel, claim_right_details};

    struct Harness {
        trigger: FocusHandle,
        panel: FocusHandle,
        dismissed: Rc<Cell<usize>>,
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
                        .focus_handle(self.panel.clone())
                        .restore_focus(self.trigger.clone())
                        .on_dismiss(move |_, _| dismissed.set(dismissed.get() + 1))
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
