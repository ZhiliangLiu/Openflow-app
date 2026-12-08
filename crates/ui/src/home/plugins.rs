use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::{Navigate, Route};

pub struct PluginsView;

impl PluginsView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl gpui_kit::EventEmitter<Navigate> for PluginsView {}

impl Render for PluginsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("plugins-page")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_3()
            .child(Label::new(t!("plugins.title")).text_2xl())
            .child(
                Label::new(t!("plugins.unavailable"))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                Button::new("plugins-back")
                    .ghost()
                    .label(t!("shell.sidebar.home"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate(Route::Home)))),
            )
    }
}
