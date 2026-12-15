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
    let precision = StyleTokens::for_style(StyleTheme::Precision);
    assert_eq!(precision.default_size, Size::Small);
    assert_eq!(precision.space.control_height, px(28.));
    assert_eq!(precision.space.row_height, px(28.));

    let tactile = StyleTokens::for_style(StyleTheme::Tactile);
    assert_eq!(tactile.default_size, Size::Medium);
    assert_eq!(tactile.space.control_height, px(32.));
    assert_eq!(tactile.space.row_height, px(32.));
}
