use gpui_kit::base::{FocusTrapElement as _, Side, StyledExt as _};
use gpui_kit::{
    AnyElement, App, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Pixels, RenderOnce, SharedString, StyleRefinement, Styled, Window, px,
    v_flex,
};
use theme::{AppTheme, Elevation};

type DismissHandler = Box<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct OverlayPanel {
    id: SharedString,
    side: Side,
    width: Pixels,
    focus: Option<FocusHandle>,
    restore: Option<FocusHandle>,
    on_dismiss: Option<DismissHandler>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl OverlayPanel {
    pub fn new(id: impl Into<SharedString>, side: Side) -> Self {
        Self {
            id: id.into(),
            side,
            width: px(300.),
            focus: None,
            restore: None,
            on_dismiss: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn width(mut self, width: impl Into<Pixels>) -> Self {
        self.width = width.into();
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
        self.on_dismiss = Some(Box::new(handler));
        self
    }
}

impl Styled for OverlayPanel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for OverlayPanel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let id = self.id;
        let side = self.side;
        let focus = self.focus;
        let restore = self.restore;
        let on_dismiss = self.on_dismiss;
        let mut panel = v_flex()
            .id(id.clone())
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
            .on_key_down(
                move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                    if event.keystroke.key != "escape" {
                        return;
                    }
                    cx.stop_propagation();
                    if let Some(handler) = &on_dismiss {
                        handler(window, cx);
                    }
                    if let Some(restore) = &restore {
                        restore.focus(window, cx);
                    }
                },
            )
            .children(self.children);
        panel = match side {
            Side::Left => panel.left_0().border_r(theme.style.border.width),
            Side::Right => panel.right_0().border_l(theme.style.border.width),
        };
        let panel = panel.refine_style(&self.style);
        match focus {
            Some(focus) => panel
                .track_focus(&focus)
                .focus_trap(format!("{id}-focus-trap"), &focus)
                .into_any_element(),
            None => panel.into_any_element(),
        }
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
        AppContext as _, Context, FocusHandle, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, Window, div, px,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::OverlayPanel;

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

    #[gpui_kit::test]
    fn overlay_panel_traps_focus_and_restores_it_on_escape(cx: &mut TestAppContext) {
        cx.update(install_theme);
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
}
