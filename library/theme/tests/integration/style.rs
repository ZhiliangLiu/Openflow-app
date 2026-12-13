use gpui_kit::component::Size;
use gpui_kit::px;
use theme::StyleTheme;
use theme::StyleTokens;

#[test]
fn style_tokens_match_spec_tables() {
    insta::assert_snapshot!(format!(
        "Precision\n{:#?}\nTactile\n{:#?}",
        StyleTokens::for_style(StyleTheme::Precision),
        StyleTokens::for_style(StyleTheme::Tactile)
    ));
}

#[test]
fn default_size_matches_control_height() {
    let precision = StyleTokens::for_style(StyleTheme::Precision);
    assert_eq!(precision.default_size, Size::Small);
    assert_eq!(precision.space.control_height, px(24.));
    assert_eq!(precision.space.row_height, px(24.));

    let tactile = StyleTokens::for_style(StyleTheme::Tactile);
    assert_eq!(tactile.default_size, Size::Medium);
    assert_eq!(tactile.space.control_height, px(32.));
    assert_eq!(tactile.space.row_height, px(32.));
}
