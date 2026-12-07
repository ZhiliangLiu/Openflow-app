use gpui_kit::Rgba;
use theme::AppearanceMode;
use theme::PaletteId;
use theme::ResolvedMode;
use theme::StyleTheme;
use theme::ThemePreference;

#[test]
fn appearance_resolves_system_and_fixed_modes() {
    assert_eq!(
        AppearanceMode::System.resolve(Some(ResolvedMode::Light)),
        ResolvedMode::Light
    );
    assert_eq!(
        AppearanceMode::System.resolve(Some(ResolvedMode::Dark)),
        ResolvedMode::Dark
    );
    assert_eq!(AppearanceMode::System.resolve(None), ResolvedMode::Dark);
    assert_eq!(
        AppearanceMode::Light.resolve(Some(ResolvedMode::Dark)),
        ResolvedMode::Light
    );
    assert_eq!(
        AppearanceMode::Dark.resolve(Some(ResolvedMode::Light)),
        ResolvedMode::Dark
    );
}

#[test]
fn preference_defaults_match_legacy() {
    let preference = ThemePreference::default();
    assert_eq!(preference.style, StyleTheme::Precision);
    assert_eq!(preference.palette, PaletteId("graphite".into()));
    assert_eq!(preference.appearance, AppearanceMode::Dark);
    assert_eq!(preference.accent_override, None);
    insta::assert_snapshot!(serde_json::to_string_pretty(&preference).unwrap());
}

#[test]
fn preference_reads_empty_partial_and_unknown_fields() {
    let empty: ThemePreference = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, ThemePreference::default());

    let partial: ThemePreference = serde_json::from_str(r#"{"appearance":"light"}"#).unwrap();
    assert_eq!(partial.appearance, AppearanceMode::Light);
    assert_eq!(partial.style, StyleTheme::Precision);
    assert_eq!(partial.palette, PaletteId("graphite".into()));

    let unknown: ThemePreference =
        serde_json::from_str(r#"{"style":"tactile","palette":"tide","future_key":{"nested":1}}"#)
            .unwrap();
    assert_eq!(unknown.style, StyleTheme::Tactile);
    assert_eq!(unknown.palette, PaletteId("tide".into()));
    assert_eq!(unknown.appearance, AppearanceMode::Dark);
    assert_eq!(unknown.accent_override, None);
}

#[test]
fn accent_override_round_trips_as_rrggbb() {
    let preference: ThemePreference =
        serde_json::from_str(r##"{"accent_override":"#409EFF"}"##).unwrap();
    assert!(
        matches!(preference.accent_override, Some(color) if color == Rgba { r: 0.2509804, g: 0.61960787, b: 1., a: 1. })
    );
    let text = serde_json::to_string(&preference).unwrap();
    assert_eq!(
        text,
        r##"{"style":"precision","palette":"graphite","appearance":"dark","accent_override":"#409eff"}"##
    );

    for text in [
        r##"{"accent_override":"#409eff80"}"##,
        r##"{"accent_override":"#fff"}"##,
    ] {
        let preference: ThemePreference = serde_json::from_str(text).unwrap();
        assert_eq!(preference.accent_override, None);
    }
    let preference: ThemePreference = serde_json::from_str(r#"{"accent_override":null}"#).unwrap();
    assert_eq!(preference.accent_override, None);
}

#[test]
fn resolved_mode_displays_lowercase() {
    assert_eq!(ResolvedMode::Light.to_string(), "light");
    assert_eq!(ResolvedMode::Dark.to_string(), "dark");
}
