use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, Context, ElementId, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    anchored, deferred, div, px,
};
use project_model::Diagnostic;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use super::mention_picker::{category_name, diagnostic_message, selector_label_text};
use super::overlay_panel::claim_right_details;
use super::{InlineAlert, StatusTone, Surface, SurfaceVariant, action_button, typography};

pub type ReferenceDismissHandler = dyn Fn(&mut Window, &mut App);

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ReferenceDetailsState {
    source: String,
    anchor: Point<Pixels>,
}

impl ReferenceDetailsState {
    pub fn new(source: impl Into<String>, anchor: Point<Pixels>) -> Self {
        Self {
            source: source.into(),
            anchor,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn anchor(&self) -> Point<Pixels> {
        self.anchor
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceDetailsContent {
    name: String,
    address: String,
    category: Option<String>,
    diagnostic: Option<String>,
    detail: Option<String>,
}

impl ReferenceDetailsContent {
    pub fn new(name: impl Into<String>, address: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            address: address.into(),
            category: None,
            diagnostic: None,
            detail: None,
        }
    }

    pub fn from_resolution(
        source: &str,
        resolution: Option<Result<&project_model::ResolvedTarget, &Diagnostic>>,
    ) -> Self {
        match resolution {
            Some(Ok(resolved)) => {
                let mut name = resolved.display_path().to_owned();
                if let Some(selector) = resolved.selector_label() {
                    let label = selector_label_text(selector);
                    if !label.is_empty() {
                        name.push_str(" · ");
                        name.push_str(&label);
                    }
                }
                Self::new(name, source).category(category_name(resolved.category()))
            }
            Some(Err(diagnostic)) => {
                let name = source
                    .strip_prefix("@{")
                    .and_then(|rest| rest.strip_suffix('}'))
                    .unwrap_or(source);
                let mut content = Self::new(name, source)
                    .diagnostic(diagnostic_message(diagnostic.code().as_str()));
                if let Some(detail) = diagnostic.expected() {
                    content.detail = Some(detail.to_owned());
                }
                content
            }
            None => Self::new(source, source)
                .diagnostic(t!("doc.reference.details.unavailable").into_owned()),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn category(mut self, category: impl Into<String>) -> Self {
        self.category = Some(category.into());
        self
    }

    pub fn diagnostic(mut self, message: impl Into<String>) -> Self {
        self.diagnostic = Some(message.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn is_jumpable(&self) -> bool {
        self.diagnostic.is_none()
    }
}

type ReferenceJumpAction = dyn Fn(&mut Window, &mut App);

#[derive(IntoElement)]
pub struct ReferenceDetailsPanel {
    id: ElementId,
    content: ReferenceDetailsContent,
    on_jump: Option<Rc<ReferenceJumpAction>>,
}

impl ReferenceDetailsPanel {
    pub fn new(id: impl Into<ElementId>, content: &ReferenceDetailsContent) -> Self {
        Self {
            id: id.into(),
            content: content.clone(),
            on_jump: None,
        }
    }

    pub fn on_jump(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_jump = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ReferenceDetailsPanel {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let alert = self.content.diagnostic.as_ref().map(|message| {
            InlineAlert::new(
                "reference-details-diagnostic",
                SharedString::from(message.clone()),
            )
            .tone(StatusTone::Danger)
            .when_some(self.content.detail.clone(), |alert, detail| {
                alert.detail(SharedString::from(detail))
            })
            .into_any_element()
        });
        let button = self
            .content
            .is_jumpable()
            .then_some(self.on_jump.clone())
            .flatten()
            .map(|handler| {
                action_button("reference-details-jump", true, cx)
                    .outline()
                    .label(t!("doc.reference.jump"))
                    .child(Kbd::label("↵"))
                    .on_click(move |_, window, cx| (handler.as_ref())(window, cx))
                    .into_any_element()
            });
        let category = self.content.category.as_ref().map(|category| {
            Tag::new()
                .outline()
                .with_size(Size::Small)
                .child(SharedString::from(category.clone()))
                .into_any_element()
        });
        Surface::new()
            .variant(SurfaceVariant::Floating)
            .w(px(320.))
            .child(
                v_flex()
                    .id(self.id)
                    .test_support()
                    .gap_2()
                    .min_w_0()
                    .p(theme.style.space.panel_padding)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                typography(div(), TypographyRole::Caption, size, cx)
                                    .text_color(muted)
                                    .child(t!("doc.reference.details.title").into_owned()),
                            )
                            .children(category),
                    )
                    .child(
                        typography(
                            div().min_w_0().truncate(),
                            TypographyRole::Control,
                            size,
                            cx,
                        )
                        .child(SharedString::from(self.content.name.clone())),
                    )
                    .child(
                        typography(div().min_w_0(), TypographyRole::Metadata, size, cx)
                            .text_color(muted)
                            .child(SharedString::from(self.content.address.clone())),
                    )
                    .when_some(alert, |column, alert| column.child(alert))
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(Kbd::label("Esc"))
                                    .child(
                                        typography(div(), TypographyRole::Caption, size, cx)
                                            .text_color(muted)
                                            .child(
                                                t!("doc.reference.details.dismiss").into_owned(),
                                            ),
                                    ),
                            )
                            .children(button),
                    ),
            )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReferenceDetailsEvent {
    Jump { source: String },
    Dismissed { source: String, restore_focus: bool },
}

pub struct ReferenceDetails {
    app_state: gpui_kit::Entity<crate::state::AppState>,
    state: Option<ReferenceDetailsState>,
    focus_handle: FocusHandle,
}

impl ReferenceDetails {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            app_state,
            state: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn open(
        &mut self,
        source: impl Into<String>,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let details = cx.weak_entity();
        claim_right_details(
            cx.entity_id(),
            move |_, cx| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.dismiss(false, cx));
                }
            },
            window,
            cx,
        );
        self.state = Some(ReferenceDetailsState::new(source, anchor));
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.state.take().is_some() {
            cx.notify();
        }
    }

    pub fn state(&self) -> Option<&ReferenceDetailsState> {
        self.state.as_ref()
    }

    pub fn content(&self, cx: &App) -> Option<ReferenceDetailsContent> {
        let state = self.state.as_ref()?;
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let resolution = snapshot
            .as_ref()
            .map(|snapshot| snapshot.resolve_reference(&state.source));
        Some(ReferenceDetailsContent::from_resolution(
            &state.source,
            resolution.as_ref().map(|result| result.as_ref()),
        ))
    }

    fn dismiss(&mut self, restore_focus: bool, cx: &mut Context<Self>) {
        let Some(state) = self.state.take() else {
            return;
        };
        cx.emit(ReferenceDetailsEvent::Dismissed {
            source: state.source,
            restore_focus,
        });
        cx.notify();
    }

    fn jump(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.state.as_ref() else {
            return;
        };
        let resolution = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| snapshot.resolve_reference(state.source()));
        if resolution.as_ref().is_some_and(|result| result.is_ok()) {
            let source = state.source.clone();
            self.state = None;
            cx.emit(ReferenceDetailsEvent::Jump { source });
        }
        cx.notify();
    }
}

impl EventEmitter<ReferenceDetailsEvent> for ReferenceDetails {}

impl Render for ReferenceDetails {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(state) = self.state.as_ref() else {
            return div().into_any_element();
        };
        let Some(content) = self.content(cx) else {
            return div().into_any_element();
        };
        let anchor = state.anchor();
        let focus_handle = self.focus_handle.clone();
        let jump_button = content.is_jumpable().then(|| {
            let details = cx.entity().downgrade();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.jump(cx));
                }
            }) as Rc<ReferenceJumpAction>
        });
        let jump_key = jump_button.clone();
        let dismiss_click = {
            let details = cx.entity().downgrade();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.dismiss(false, cx));
                }
            }) as Rc<ReferenceDismissHandler>
        };
        let dismiss_key = {
            let details = cx.entity().downgrade();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.dismiss(true, cx));
                }
            }) as Rc<ReferenceDismissHandler>
        };
        let panel = match jump_button {
            Some(handler) => ReferenceDetailsPanel::new("reference-details-panel", &content)
                .on_jump(move |window, cx| (handler.as_ref())(window, cx)),
            None => ReferenceDetailsPanel::new("reference-details-panel", &content),
        };
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .position(anchor)
                .snap_to_window_with_margin(px(8.))
                .child(
                    div()
                        .id("reference-details")
                        .role(Role::Dialog)
                        .aria_label(t!("doc.reference.details.title").into_owned())
                        .key_context("ReferenceDetails")
                        .track_focus(&focus_handle)
                        .occlude()
                        .on_mouse_down_out(move |_, window, cx| {
                            (dismiss_click.as_ref())(window, cx)
                        })
                        .on_key_down(move |event: &KeyDownEvent, window, cx| {
                            if event.keystroke.key == "escape" {
                                (dismiss_key.as_ref())(window, cx);
                                cx.stop_propagation();
                            } else if event.keystroke.key == "enter"
                                && let Some(handler) = jump_key.as_ref()
                            {
                                (handler.as_ref())(window, cx);
                                cx.stop_propagation();
                            }
                        })
                        .child(panel),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::base::test_support::texts;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Context, IntoElement, Render, TestAppContext, Window};

    use super::ReferenceDetailsContent;
    use super::ReferenceDetailsPanel;
    use theme::{ThemePreference, ThemeRegistry};

    struct PanelHost {
        content: ReferenceDetailsContent,
        jumped: Rc<Cell<usize>>,
    }

    impl Render for PanelHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let jumped = self.jumped.clone();
            ReferenceDetailsPanel::new("reference-details-test", &self.content)
                .on_jump(move |_, _| jumped.set(jumped.get() + 1))
        }
    }

    fn install_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    #[gpui_kit::test]
    fn a_broken_reference_shows_the_diagnostic_and_no_jump_action(cx: &mut TestAppContext) {
        install_theme(cx);
        let jumped = Rc::new(Cell::new(0));
        let (_host, window) = cx.add_window_view(|_, _| PanelHost {
            content: ReferenceDetailsContent::new("linxiao/elder", "@{linxiao/elder}")
                .diagnostic("The referenced object was not found"),
            jumped: jumped.clone(),
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.try_find("reference-details-diagnostic").is_some());
            assert!(window.try_find("reference-details-jump").is_none());
        });
    }

    #[gpui_kit::test]
    fn a_valid_reference_offers_the_localized_jump_action_with_enter(cx: &mut TestAppContext) {
        install_theme(cx);
        let jumped = Rc::new(Cell::new(0));
        let (_host, window) = cx.add_window_view(|_, _| PanelHost {
            content: ReferenceDetailsContent::new("林霄 · 老年", "@{linxiao/elder}"),
            jumped: jumped.clone(),
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.try_find("reference-details-jump").is_some());
            assert!(texts(window).iter().any(|text| text.text() == "↵"));
            window.click("reference-details-jump", cx);
        });
        assert_eq!(jumped.get(), 1);
    }
}
