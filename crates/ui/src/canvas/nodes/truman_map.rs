use gpui_kit::base::v_flex;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::projection::NodeViewModel;
use crate::design::typography;

pub fn body(_view: &NodeViewModel, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .w_full()
        .min_w_0()
        .child(
            typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                .text_color(theme.colors.text.muted)
                .child(Label::new(t!("node.truman_map.unavailable"))),
        )
        .into_any_element()
}
