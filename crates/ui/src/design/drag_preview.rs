use gpui_kit::*;
use theme::{AppTheme, Elevation, TypographyRole};

use crate::design::typography;

pub struct DragPreview {
    name: String,
}

impl DragPreview {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl Render for DragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        div()
            .px(theme.style.space.control_padding_x)
            .py(theme.style.space.field_detail_gap)
            .rounded(theme.style.radius.md)
            .bg(theme.colors.surface.raised)
            .shadow(theme.floating_shadow(Elevation::Popover))
            .child(
                typography(div(), TypographyRole::Control, theme.style.default_size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(self.name.clone()),
            )
    }
}
