use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::Icon;
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant,
};
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::shell::root::Navigate;

pub struct PluginsView;

impl PluginsView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl gpui_kit::EventEmitter<Navigate> for PluginsView {}

impl Render for PluginsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("plugins-page")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_3()
            .child(Label::new(t!("plugins.title")).text_2xl())
            .child(
                Empty::new().header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(IconName::Puzzle)),
                        )
                        .description(
                            EmptyDescription::new().child(Label::new(t!("plugins.unavailable"))),
                        ),
                ),
            )
    }
}
