use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::motion::transition_with_status;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable, FocusableExt as _, Icon, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement, ParentElement,
    Pixels, RenderOnce, Styled as _, Window, div, radians,
};
use theme::{AppTheme, FocusRingPlacement};

use super::icons::{Concept, concept};
use super::scaled;
use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing, transition_policy};

type ChangeHandler = dyn Fn(&bool, &mut Window, &mut App);

fn expansion_targets(expanded: bool) -> (f32, f32) {
    if expanded { (1., FRAC_PI_2) } else { (0., 0.) }
}

fn height_target(expanded: bool, measured: Option<Pixels>) -> Pixels {
    if expanded {
        measured.unwrap_or(Pixels::ZERO)
    } else {
        Pixels::ZERO
    }
}

struct DisclosureState {
    summary_focus: FocusHandle,
    body_focus: FocusHandle,
    height: Option<Pixels>,
    seen_collapsed: bool,
    body_was_focused: bool,
}

#[derive(IntoElement)]
pub struct Disclosure {
    id: ElementId,
    expanded: bool,
    summary: Option<AnyElement>,
    on_change: Option<Rc<ChangeHandler>>,
    size: Option<Size>,
    disabled: bool,
    bordered: bool,
    children: Vec<AnyElement>,
}

impl Disclosure {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            expanded: false,
            summary: None,
            on_change: None,
            size: None,
            disabled: false,
            bordered: false,
            children: Vec::new(),
        }
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn summary(mut self, summary: impl IntoElement) -> Self {
        self.summary = Some(summary.into_any_element());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Disclosure {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Sizable for Disclosure {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for Disclosure {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Disclosure {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.children.is_empty() {
            let theme = cx.global::<AppTheme>();
            let size = self.size.unwrap_or(theme.style.default_size);
            let metrics = theme.style.size_metrics(size);
            let icon_size = scaled(metrics.icon, cx);
            let gap = scaled(metrics.gap, cx);
            let focus_shadow =
                theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.raised);
            let expanded = self.expanded;
            let disabled = self.disabled;
            let bordered = self.bordered;
            let (_, chevron_target) = expansion_targets(expanded);
            let summary = self.summary.take();
            let on_change = self.on_change.clone();
            let summary_button = Button::new(self.id.clone())
                .ghost()
                .with_size(size)
                .disabled(disabled)
                .focus_ring(false)
                .aria_expanded(expanded)
                .w_full()
                .justify_start()
                .when(!bordered, |button| button.px_0())
                .when(!disabled, |button| {
                    button.focus_visible(move |style| style.shadow(focus_shadow))
                })
                .when_some(on_change, |button, handler| {
                    button.on_click(move |_, window, cx| handler(&!expanded, window, cx))
                })
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(gap)
                        .child(
                            Icon::new(concept(Concept::Expand))
                                .with_size(Size::Size(icon_size))
                                .rotate(radians(chevron_target)),
                        )
                        .when_some(summary, |row, summary| row.child(summary)),
                );
            let mut root = v_flex().w_full().min_w_0();
            if bordered {
                root = root
                    .rounded(theme.style.radius.md)
                    .border(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .p(theme.style.space.panel_padding);
            }
            return root.child(summary_button);
        }
        let state = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(self.id.clone()), "disclosure-state".into()),
            cx,
            |_, cx| DisclosureState {
                summary_focus: cx.focus_handle(),
                body_focus: cx.focus_handle(),
                height: None,
                seen_collapsed: false,
                body_was_focused: false,
            },
        );
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(size);
        let icon_size = scaled(metrics.icon, cx);
        let gap = scaled(metrics.gap, cx);
        let normal = theme.style.motion.normal;
        let focus_shadow = theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.raised);
        let expanded = self.expanded;
        let disabled = self.disabled;
        let measured = state.read(cx).height;
        let seen_collapsed = state.read(cx).seen_collapsed;
        let summary_focus = state.read(cx).summary_focus.clone();
        let body_focus = state.read(cx).body_focus.clone();
        let reduced_motion = cx.reduce_motion();
        let bordered = self.bordered;
        let (opacity_target, chevron_target) = expansion_targets(expanded);

        let opacity_policy = transition_policy(
            MotionDuration::Normal,
            if expanded {
                MotionEasing::Enter
            } else {
                MotionEasing::Exit
            },
            MotionChannel::Opacity,
            cx,
        );
        let height_policy = transition_policy(
            MotionDuration::Emphasis,
            MotionEasing::Move,
            MotionChannel::Spatial,
            cx,
        );
        let height_policy = if expanded {
            height_policy
        } else {
            height_policy.delay(normal)
        };
        let closing_reduced = reduced_motion && !expanded;
        let opacity = if closing_reduced {
            0.
        } else {
            transition_with_status(
                ElementId::NamedChild(Arc::new(self.id.clone()), "body-opacity".into()),
                opacity_target,
                opacity_policy,
                window,
                cx,
            )
            .value
            .clamp(0., 1.)
        };
        let initially_expanded = expanded && measured.is_none() && !seen_collapsed;
        let height = if initially_expanded {
            None
        } else {
            Some(
                transition_with_status(
                    ElementId::NamedChild(Arc::new(self.id.clone()), "body-height".into()),
                    height_target(expanded, measured),
                    height_policy,
                    window,
                    cx,
                )
                .value,
            )
        };
        let chevron = motion::transition(
            ElementId::NamedChild(Arc::new(self.id.clone()), "chevron".into()),
            chevron_target,
            MotionDuration::Normal,
            MotionEasing::Move,
            MotionChannel::Spatial,
            window,
            cx,
        );
        let show_body = expanded || (!reduced_motion && opacity > 0.);
        let show_wrapper = expanded
            || (!reduced_motion
                && (opacity > 0. || height.is_some_and(|height| height > Pixels::ZERO)));

        let summary = self.summary.take();
        let on_change = self.on_change.clone();
        let summary_button = Button::new(self.id.clone())
            .ghost()
            .with_size(size)
            .disabled(disabled)
            .focus_ring(false)
            .track_focus(&summary_focus)
            .aria_expanded(expanded)
            .w_full()
            .justify_start()
            .when(!bordered, |button| button.px_0())
            .when(!disabled, |button| {
                button.focus_visible(move |style| style.shadow(focus_shadow))
            })
            .when_some(on_change, |button, handler| {
                button.on_click(move |_, window, cx| handler(&!expanded, window, cx))
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(gap)
                    .child(
                        Icon::new(concept(Concept::Expand))
                            .with_size(Size::Size(icon_size))
                            .rotate(radians(chevron)),
                    )
                    .when_some(summary, |row, summary| row.child(summary)),
            );

        let children = std::mem::take(&mut self.children);
        let inner = v_flex().w_full().min_w_0().flex_none().children(children);
        let body_focus_for_prepaint = body_focus.clone();
        let measure_state = state.clone();
        let measured_wrapper = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .track_focus(&body_focus)
            .tab_stop(false)
            .child(inner)
            .on_children_prepainted(move |bounds, window, cx| {
                let focused = body_focus_for_prepaint.contains_focused(window, cx);
                let height = bounds.first().map(|bounds| bounds.size.height);
                let measure_state = measure_state.clone();
                window.defer(cx, move |_, cx| {
                    measure_state.update(cx, |state, cx| {
                        state.body_was_focused = focused;
                        if let Some(height) = height
                            && state.height != Some(height)
                        {
                            state.height = Some(height);
                            cx.notify();
                        }
                    });
                });
            });

        let mut body = div().w_full().min_w_0().overflow_hidden();
        if let Some(height) = height {
            body = body.h(height);
        }
        if show_body {
            body = body.opacity(opacity).child(measured_wrapper);
        }

        let root_state = state.clone();
        let root_body_focus = body_focus.clone();
        let root_summary_focus = summary_focus.clone();
        let mut root = v_flex()
            .w_full()
            .min_w_0()
            .on_children_prepainted(move |_, window, cx| {
                let body_focused = !expanded
                    && (root_body_focus.contains_focused(window, cx)
                        || root_state.read(cx).body_was_focused);
                let root_state = root_state.clone();
                let focus = root_summary_focus.clone();
                window.defer(cx, move |window, cx| {
                    root_state.update(cx, |state, _| {
                        if !expanded {
                            state.seen_collapsed = true;
                        }
                        if body_focused {
                            state.body_was_focused = false;
                        }
                    });
                    if body_focused {
                        focus.focus(window, cx);
                    }
                });
            })
            .when(bordered, |root| {
                root.border(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .rounded(theme.style.radius.md)
                    .p(theme.style.space.panel_padding)
            })
            .child(summary_button);
        if show_wrapper {
            root = root.child(body);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::v_flex;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, TestSupportExt as _, Window, div, px,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{Disclosure, expansion_targets, height_target};

    fn theme() -> AppTheme {
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)
    }

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(theme(), cx);
    }

    struct DisclosureHost;

    impl Render for DisclosureHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .gap_4()
                .child(
                    div().w(px(320.)).child(
                        Disclosure::new("disclosure-plain")
                            .expanded(true)
                            .summary("Plain")
                            .child(div().id("plain-body").test_support().h(px(40.))),
                    ),
                )
                .child(
                    div().w(px(320.)).child(
                        Disclosure::new("disclosure-bordered")
                            .bordered(true)
                            .expanded(true)
                            .summary("Bordered")
                            .child(div().id("bordered-body").test_support().h(px(40.))),
                    ),
                )
        }
    }

    #[test]
    fn expansion_channels_have_independent_targets() {
        let (closed_opacity, closed_chevron) = expansion_targets(false);
        let (open_opacity, open_chevron) = expansion_targets(true);

        assert_eq!(closed_opacity, 0.);
        assert_eq!(open_opacity, 1.);
        assert_eq!(closed_chevron, 0.);
        assert_eq!(open_chevron, std::f32::consts::FRAC_PI_2);
    }

    #[test]
    fn collapse_then_reopen_preserves_current_sample() {
        let measured = Some(px(120.));

        assert_eq!(height_target(false, measured), px(0.));
        assert_eq!(height_target(true, measured), px(120.));
        assert_eq!(height_target(true, None), px(0.));
    }

    #[gpui_kit::test]
    fn bordered_disclosure_wraps_the_summary_without_changing_expansion(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let inset = theme().style.border.width + theme().style.space.panel_padding;
        let (_, window) = cx.add_window_view(|_, _| DisclosureHost);
        window.update(|window, cx| {
            window.render_frame(cx);
            let plain = window.find("disclosure-plain");
            let bordered = window.find("disclosure-bordered");
            assert_eq!(plain.expanded(), Some(true));
            assert_eq!(bordered.expanded(), Some(true));
            let width_gap = plain.bounds().size.width - bordered.bounds().size.width;
            let edge_gap = bordered.bounds().origin.x - plain.bounds().origin.x;
            assert!(((width_gap - inset * 2.) / px(1.)).abs() < 0.5);
            assert!(((edge_gap - inset) / px(1.)).abs() < 0.5);
            assert!(window.try_find("plain-body").is_some());
            assert!(window.try_find("bordered-body").is_some());
        });
    }
}
