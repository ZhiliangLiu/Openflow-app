use gpui_kit::component::Size;
use gpui_kit::px;
use theme::StyleTheme;
use theme::StyleTokens;

fn portable_style_tokens(style: StyleTheme) -> StyleTokens {
    let mut tokens = StyleTokens::for_style(style).clone();
    tokens.font.family = "<platform>";
    tokens.font.mono_family = "<platform>";
    tokens
}

#[test]
fn style_tokens_match_spec_tables() {
    insta::assert_snapshot!(format!(
        "Precision\n{:#?}\nTactile\n{:#?}",
        portable_style_tokens(StyleTheme::Precision),
        portable_style_tokens(StyleTheme::Tactile)
    ));
}

#[test]
fn default_size_matches_control_height() {
    for style in [StyleTheme::Precision, StyleTheme::Tactile] {
        let tokens = StyleTokens::for_style(style);
        assert_eq!(tokens.default_size, Size::Medium);
        assert_eq!(tokens.space.control_height, px(32.));
        assert_eq!(tokens.space.row_height, px(32.));
    }
}
