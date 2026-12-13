use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use gpui_kit::base::h_flex;
use gpui_kit::base::text::{CodeBlock, TextViewState};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{Disableable, FocusableExt as _, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Action, App, ClickEvent, ClipboardItem, ElementId, Entity, FocusHandle, HighlightStyle,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, RenderOnce,
    SharedString, StyleRefinement, Styled, Subscription, Task, Transformation, WeakEntity, Window,
    div, size,
};
use rust_i18n::t;
use theme::{AppTheme, Elevation, FocusRingPlacement, ResolvedMode, StyleTheme, TypographyRole};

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

struct ButtonPress {
    pressed: bool,
    _activation: Subscription,
}

pub(super) fn tactile_press(
    button: Button,
    id: &ElementId,
    enabled: bool,
    raised: bool,
    scale_icon: bool,
    window: &mut Window,
    cx: &mut App,
) -> (Button, f32) {
    let theme = cx.global::<AppTheme>();
    if theme.style_theme != StyleTheme::Tactile {
        return (button, 1.);
    }
    let control_shadow = raised.then(|| theme.shadow(Elevation::Control));
    let state = window.use_keyed_state((id.clone(), "button-press"), cx, |window, cx| {
        let activation =
            cx.observe_window_activation(window, |state: &mut ButtonPress, window, cx| {
                if !window.is_window_active() && state.pressed {
                    state.pressed = false;
                    cx.notify();
                }
            });
        ButtonPress {
            pressed: false,
            _activation: activation,
        }
    });
    let active = window.is_window_active();
    let pressed = active && enabled && state.read(cx).pressed;
    let scale = if scale_icon {
        motion::transition(
            (id.clone(), "press-icon"),
            if pressed && !cx.reduce_motion() {
                0.94
            } else {
                1.
            },
            if !pressed && active && enabled {
                MotionDuration::Fast
            } else {
                MotionDuration::Instant
            },
            MotionEasing::Move,
            MotionChannel::Spatial,
            window,
            cx,
        )
    } else {
        1.
    };
    let release = {
        let state = state.clone();
        move |_: &gpui_kit::MouseUpEvent, _: &mut Window, cx: &mut App| {
            state.update(cx, |state, cx| {
                if state.pressed {
                    state.pressed = false;
                    cx.notify();
                }
            });
        }
    };
    let button = button
        .when_some(control_shadow, |button, shadow| {
            Styled::shadow(button, shadow).when(pressed, |button| button.shadow_none())
        })
        .when(enabled, |button| {
            button
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        state.pressed = true;
                        cx.notify();
                    });
                })
                .on_mouse_up(MouseButton::Left, release.clone())
                .on_mouse_up_out(MouseButton::Left, release)
        });
    (button, scale)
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
    reveal_group: Option<SharedString>,
    size: Option<Size>,
    focus: Option<FocusHandle>,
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
            reveal_group: None,
            size: None,
            focus: None,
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

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn confirming(mut self, icon: impl Into<Icon>) -> Self {
        self.confirming = Some(icon.into());
        self
    }

    pub(crate) fn reveal_on_hover(mut self, group: impl Into<SharedString>) -> Self {
        self.reveal_group = Some(group.into());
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
            .selected(self.selected)
            .when_some(self.focus.clone(), |button, focus| {
                button.track_focus(&focus)
            });
        let (pressed_button, press_scale) = tactile_press(
            button,
            &self.id,
            !self.disabled && self.on_click.is_some(),
            matches!(self.variant, IconButtonVariant::Outline),
            self.confirming.is_none(),
            window,
            cx,
        );
        button = pressed_button;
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
            None if press_scale != 1. => self
                .icon
                .transform(Transformation::scale(size(press_scale, press_scale))),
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
        button = button.when_some(self.reveal_group, |button, group| {
            button
                .opacity(0.)
                .group_hover(group, |style| style.opacity(1.))
                .focus(|style| style.opacity(1.))
        });
        let confirmation = confirmation.map(|state| IconConfirmation(state.downgrade()));
        button.when_some(self.on_click, |button, handler| {
            button.on_click(move |event, window, cx| {
                handler(event, window, cx, confirmation.clone());
            })
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MarkdownStyleKey {
    dark: bool,
    primary_bits: [u32; 4],
    sunken_bits: [u32; 4],
    top_padding_bits: u32,
}

fn hsla_bits(color: gpui_kit::Hsla) -> [u32; 4] {
    [
        color.h.to_bits(),
        color.s.to_bits(),
        color.l.to_bits(),
        color.a.to_bits(),
    ]
}

thread_local! {
    static CACHED_MARKDOWN_STYLE: RefCell<Option<(MarkdownStyleKey, TextViewStyle)>> =
        const { RefCell::new(None) };
}

pub(crate) fn empty_code_block_highlighter()
-> Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync> {
    static HIGHLIGHTER: OnceLock<
        Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>,
    > = OnceLock::new();
    HIGHLIGHTER.get_or_init(|| Arc::new(|_| Vec::new())).clone()
}

fn cached_markdown_text_view_style(cx: &App) -> TextViewStyle {
    let theme = cx.global::<AppTheme>();
    let style_tokens = &theme.style;
    let height = style_tokens.size_metrics(Size::XSmall).button_height;
    let top_padding = scaled(
        height + style_tokens.space.control_gap + style_tokens.space.control_padding_x,
        cx,
    );
    let dark = matches!(theme.mode, ResolvedMode::Dark);
    let key = MarkdownStyleKey {
        dark,
        primary_bits: hsla_bits(theme.colors.text.primary),
        sunken_bits: hsla_bits(theme.colors.surface.sunken),
        top_padding_bits: f32::from(top_padding).to_bits(),
    };
    CACHED_MARKDOWN_STYLE.with(|cache| {
        if let Some((cached_key, cached_style)) = cache.borrow().as_ref()
            && *cached_key == key
        {
            return cached_style.clone();
        }
        let mut code_block = StyleRefinement::default()
            .bg(theme.colors.surface.sunken)
            .text_color(theme.colors.text.primary);
        code_block.padding.top = Some(top_padding.into());
        let mut style = TextViewStyle::default()
            .inline_code(HighlightStyle {
                color: Some(theme.colors.text.primary),
                background_color: Some(theme.colors.surface.sunken),
                ..Default::default()
            })
            .code_block(code_block);
        style.is_dark = dark;
        style.highlight_theme = match theme.mode {
            ResolvedMode::Light => HighlightTheme::default_light(),
            ResolvedMode::Dark => HighlightTheme::default_dark(),
        };
        *cache.borrow_mut() = Some((key, style.clone()));
        style
    })
}

fn markdown_with_code_copy_style(state: &Entity<TextViewState>, cx: &App, muted: bool) -> TextView {
    let theme = cx.global::<AppTheme>();
    let view = TextView::new(state)
        .style(cached_markdown_text_view_style(cx))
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
        });
    if muted {
        view.text_color(theme.colors.text.secondary)
    } else {
        view
    }
}

pub(crate) fn markdown_with_code_copy(state: &Entity<TextViewState>, cx: &App) -> TextView {
    markdown_with_code_copy_style(state, cx, false)
}

pub(crate) fn muted_markdown_with_code_copy(state: &Entity<TextViewState>, cx: &App) -> TextView {
    markdown_with_code_copy_style(state, cx, true)
}

fn confirmation_frame(phase: f32) -> (bool, f32) {
    let visibility = phase.clamp(0., 1.) * 2. - 1.;
    (visibility >= 0., visibility.abs())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use gpui_kit::component::highlighter::HighlightTheme;
    use gpui_kit::prelude::FluentBuilder;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window,
        div,
    };
    use theme::{AppTheme, ResolvedMode, StyleTheme, ThemePreference, ThemeRegistry};

    use super::{IconButton, IconConfirmation, confirmation_frame, markdown_text_view_style};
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

    #[gpui_kit::test]
    fn markdown_style_follows_the_active_palette_and_appearance(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let registry = ThemeRegistry::with_builtins();
        for palette in registry.palettes() {
            for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                let app_theme = AppTheme::resolve(StyleTheme::Precision, palette, mode, None);
                cx.update(|cx| theme::install(app_theme.clone(), cx));
                cx.update(|cx| {
                    let style = markdown_text_view_style(cx);
                    assert_eq!(style.is_dark, matches!(mode, ResolvedMode::Dark));
                    assert_eq!(
                        style.highlight_theme.appearance,
                        if matches!(mode, ResolvedMode::Dark) {
                            gpui_kit::component::ThemeMode::Dark
                        } else {
                            gpui_kit::component::ThemeMode::Light
                        }
                    );
                    if matches!(mode, ResolvedMode::Dark) {
                        assert!(Arc::ptr_eq(
                            &style.highlight_theme,
                            &HighlightTheme::default_dark()
                        ));
                        assert!(!Arc::ptr_eq(
                            &style.highlight_theme,
                            &HighlightTheme::default_light()
                        ));
                    }
                    assert_eq!(
                        style.inline_code.background_color,
                        Some(app_theme.colors.surface.sunken)
                    );
                    assert_eq!(style.inline_code.color, Some(app_theme.colors.text.primary));
                });
            }
        }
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
                    copy_action("confirming-button", |_| "Example message".to_owned())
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
