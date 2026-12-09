use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable;
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant,
};
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::typography;
use crate::shell::root::Navigate;

pub struct PluginsView;

impl PluginsView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl gpui_kit::EventEmitter<Navigate> for PluginsView {}

impl Render for PluginsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        v_flex()
            .id("plugins-page")
            .size_full()
            .overflow_y_scroll()
            .pt(px(48.))
            .px(px(48.))
            .pb(px(40.))
            .gap(px(20.))
            .child(typography(
                Label::new(t!("plugins.title")),
                TypographyRole::PageTitle,
                size,
                cx,
            ))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1000.))
                    .h(px(402.))
                    .items_center()
                    .justify_center()
                    .bg(colors.surface.panel)
                    .border(style.border.width)
                    .border_color(colors.border.default)
                    .rounded(style.radius.lg)
                    .child(
                        Empty::new().border_0().header(
                            EmptyHeader::new()
                                .media(
                                    EmptyMedia::new()
                                        .with_variant(EmptyMediaVariant::Icon)
                                        .child(Icon::new(IconName::Puzzle).small()),
                                )
                                .description(
                                    EmptyDescription::new().child(
                                        typography(
                                            Label::new(t!("plugins.unavailable")),
                                            TypographyRole::Caption,
                                            size,
                                            cx,
                                        )
                                        .text_color(colors.text.muted),
                                    ),
                                ),
                        ),
                    ),
            )
    }
}
