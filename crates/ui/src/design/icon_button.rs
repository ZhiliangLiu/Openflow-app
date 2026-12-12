use std::rc::Rc;

use gpui_kit::base::h_flex;
use gpui_kit::base::text::TextViewState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{Disableable, FocusableExt as _, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Action, App, ClickEvent, ClipboardItem, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, SharedString, StyleRefinement, Styled as _, Task,
    Transformation, WeakEntity, Window, div, size,
};
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use crate::motion::{self, MotionChannel, MotionDuration, MotionEasing};

use super::icons::{Concept, concept};
use super::{scaled, typography};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum IconButtonVariant {
    #[default]
    Ghost,
    Outline,
}

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App, Option<IconConfirmation>);

#[derive(Clone)]
pub struct IconConfirmation(WeakEntity<Option<Task<()>>>);

impl IconConfirmation {
    pub fn confirm(&self, window: &Window, cx: &mut App) {
        let Some(state) = self.0.upgrade() else {
            return;
        };
        let motion = cx.global::<AppTheme>().style.motion;
        let hold = if window.is_window_active() && !cx.reduce_motion() {
            motion.confirm_hold + motion.fast
        } else {
            motion.confirm_hold
        };
        state.update(cx, |reset, cx| {
            *reset = Some(cx.spawn(async move |state, cx| {
                cx.background_executor().timer(hold).await;
                if let Some(state) = state.upgrade() {
                    state.update(cx, |reset, cx| {
                        *reset = None;
                        cx.notify();
                    });
                }
            }));
            cx.notify();
        });
    }
}

#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    variant: IconButtonVariant,
    selected: bool,
    disabled: bool,
    shortcut: Option<Box<dyn Action>>,
    confirming: Option<Icon>,
    size: Option<Size>,
    on_click: Option<Rc<ClickHandler>>,
}

impl IconButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            variant: IconButtonVariant::default(),
            selected: false,
            disabled: false,
            shortcut: None,
            confirming: None,
            size: None,
            on_click: None,
        }
    }

    pub fn variant(mut self, variant: IconButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn shortcut(mut self, action: &dyn Action) -> Self {
        self.shortcut = Some(action.boxed_clone());
        self
    }

    pub fn confirming(mut self, icon: impl Into<Icon>) -> Self {
        self.confirming = Some(icon.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(move |event, window, cx, confirmation| {
            handler(event, window, cx);
            if let Some(confirmation) = confirmation {
                confirmation.confirm(window, cx);
            }
        }));
        self
    }

    pub fn on_click_with_confirmation(
        self,
        icon: impl Into<Icon>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App, IconConfirmation) + 'static,
    ) -> Self {
        let mut button = self.confirming(icon);
        button.on_click = Some(Rc::new(move |event, window, cx, confirmation| {
            if let Some(confirmation) = confirmation {
                handler(event, window, cx, confirmation);
            }
        }));
        button
    }
}

impl Sizable for IconButton {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for IconButton {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for IconButton {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let button_size = self.size.unwrap_or(theme.style.default_size);
        let metrics = theme.style.size_metrics(button_size);
        let height = scaled(metrics.button_height, cx);
        let mut button = Button::new(self.id.clone())
            .with_size(button_size)
            .size(height)
            .disabled(self.disabled)
            .focus_ring(false)
            .focus_visible(|style| {
                style.shadow(
                    theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel),
                )
            })
            .accessibility_label(self.label.clone())
            .selected(self.selected);
        let confirmation = self.confirming.as_ref().map(|_| {
            window.use_keyed_state((self.id.clone(), "confirming"), cx, |_, _| None::<Task<()>>)
        });
        let confirmed = confirmation
            .as_ref()
            .is_some_and(|state| state.read(cx).is_some());
        let icon = match self.confirming {
            Some(confirming) => {
                let phase = motion::transition(
                    (self.id, "confirmation-icon"),
                    if confirmed { 1.0 } else { 0.0 },
                    if confirmed && window.is_window_active() {
                        MotionDuration::Fast
                    } else {
                        MotionDuration::Instant
                    },
                    MotionEasing::Move,
                    MotionChannel::Spatial,
                    window,
                    cx,
                );
                let (show_confirmation, opacity) = confirmation_frame(phase);
                let icon = if show_confirmation {
                    confirming
                } else {
                    self.icon
                };
                if opacity == 1.0 {
                    icon
                } else {
                    let scale = 0.6 + 0.4 * opacity;
                    icon.transform(Transformation::scale(size(scale, scale)).with_alpha(opacity))
                }
            }
            None => self.icon,
        };
        button = button.icon(icon);
        button = match self.variant {
            IconButtonVariant::Ghost => button.ghost(),
            IconButtonVariant::Outline => button.outline(),
        };
        button = match &self.shortcut {
            Some(action) => button.tooltip_with_action(self.label, &**action, None),
            None => button.tooltip(self.label),
        };
        let confirmation = confirmation.map(|state| IconConfirmation(state.downgrade()));
        button.when_some(self.on_click, |button, handler| {
            button.on_click(move |event, window, cx| {
                handler(event, window, cx, confirmation.clone());
            })
        })
    }
}

pub(crate) fn markdown_with_code_copy(state: &Entity<TextViewState>, cx: &App) -> TextView {
    let style = &cx.global::<AppTheme>().style;
    let height = style.size_metrics(Size::XSmall).button_height;
    let top_padding = scaled(
        height + style.space.control_gap + style.space.control_padding_x,
        cx,
    );
    let mut code_block = StyleRefinement::default();
    code_block.padding.top = Some(top_padding.into());

    TextView::new(state)
        .style(TextViewStyle::default().code_block(code_block))
        .code_block_actions(|block, _, cx| {
            let code = block.code();
            h_flex()
                .gap(cx.global::<AppTheme>().style.space.control_gap)
                .when_some(block.lang().filter(|lang| !lang.is_empty()), |row, lang| {
                    row.child(
                        typography(div(), TypographyRole::Metadata, Size::XSmall, cx)
                            .text_color(cx.global::<AppTheme>().colors.text.muted)
                            .child(lang),
                    )
                })
                .child(
                    IconButton::new("copy-code", concept(Concept::Copy), t!("design.copy_code"))
                        .with_size(Size::XSmall)
                        .confirming(concept(Concept::Copied))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                        }),
                )
        })
}

fn confirmation_frame(phase: f32) -> (bool, f32) {
    let visibility = phase.clamp(0., 1.) * 2. - 1.;
    (visibility >= 0., visibility.abs())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::prelude::FluentBuilder;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window,
        div,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    use super::{IconButton, IconConfirmation, confirmation_frame};
    use crate::agent::cards::copy_action;
    use crate::design::icons::{Concept, concept};

    #[test]
    fn confirmation_swaps_icons_at_zero_opacity() {
        assert_eq!(confirmation_frame(0.), (false, 1.));
        assert_eq!(confirmation_frame(0.25), (false, 0.5));
        assert_eq!(confirmation_frame(0.5), (true, 0.));
        assert_eq!(confirmation_frame(0.75), (true, 0.5));
        assert_eq!(confirmation_frame(1.), (true, 1.));
    }

    struct ConfirmationFixture {
        mounted: bool,
        copy_message: bool,
        clicked: Rc<RefCell<Option<IconConfirmation>>>,
    }

    impl Render for ConfirmationFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicked = self.clicked.clone();
            div().size_full().when(self.mounted, |root| {
                let button = if self.copy_message {
                    copy_action("confirming-button", "Example message".into())
                } else {
                    IconButton::new("confirming-button", concept(Concept::Copy), "Copy")
                        .on_click_with_confirmation(
                            concept(Concept::Copied),
                            move |_, _, _, confirmation| {
                                *clicked.borrow_mut() = Some(confirmation);
                            },
                        )
                };
                root.child(button)
            })
        }
    }

    #[gpui_kit::test]
    fn successful_click_restarts_confirmation_and_unmount_cancels(cx: &mut TestAppContext) {
        let hold = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
            cx.global::<AppTheme>().style.motion.confirm_hold
        });
        let executor = cx.background_executor.clone();
        let clicked = Rc::new(RefCell::new(None));
        let (view, window) = cx.add_window_view(|_, _| ConfirmationFixture {
            mounted: true,
            copy_message: false,
            clicked: clicked.clone(),
        });
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        window.update(|window, cx| window.click("confirming-button", cx));
        assert!(clicked.borrow().is_some());
        let Some(confirmation) = clicked.borrow_mut().take() else {
            return;
        };
        let is_confirmed = |cx: &App| {
            confirmation
                .0
                .upgrade()
                .is_some_and(|state| state.read(cx).is_some())
        };
        window.update(|window, cx| {
            assert!(!is_confirmed(cx));
            confirmation.confirm(window, cx);
            assert!(is_confirmed(cx));
        });
        window.run_until_parked();
        executor.advance_clock(hold / 2);
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.copy_message = true;
                cx.notify();
            });
            window.click("confirming-button", cx);
            let copied = cx.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(copied.as_deref(), Some("Example message"));
        });
        window.run_until_parked();
        executor.advance_clock(hold / 2);
        window.run_until_parked();
        window.update(|_, cx| assert!(is_confirmed(cx)));
        executor.advance_clock(hold);
        window.run_until_parked();
        window.update(|window, cx| {
            assert!(!is_confirmed(cx));
            confirmation.confirm(window, cx);
            view.update(cx, |view, cx| {
                view.mounted = false;
                cx.notify();
            });
            window.render_frame(cx);
        });
        window.run_until_parked();
        window.update(|_, _| assert!(confirmation.0.upgrade().is_none()));
    }
}
