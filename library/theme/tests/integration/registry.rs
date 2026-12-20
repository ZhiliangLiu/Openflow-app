use serde_json::Value;
use serde_json::json;
use theme::AppTheme;
use theme::AppearanceMode;
use theme::ColorPalette;
use theme::PaletteError;
use theme::PaletteFormat;
use theme::PaletteId;
use theme::ResolvedMode;
use theme::StyleTheme;
use theme::StyleTokens;
use theme::ThemePreference;
use theme::ThemeRegistry;

const FIXTURE_JSON: &str = include_str!("../fixtures/palette.json");
const FIXTURE_TOML: &str = include_str!("../fixtures/palette.toml");

fn json_with(mutation: impl FnOnce(&mut Value)) -> String {
    let mut value: Value = serde_json::from_str(FIXTURE_JSON).unwrap();
    mutation(&mut value);
    serde_json::to_string(&value).unwrap()
}

#[test]
fn builtins_are_listed_in_order() {
    let registry = ThemeRegistry::with_builtins();
    let ids: Vec<&str> = registry
        .palettes()
        .map(|palette| palette.id.0.as_str())
        .collect();
    assert_eq!(ids, ["graphite", "paper", "tide"]);
    assert!(registry.palette(&PaletteId("paper".into())).is_some());
}

#[test]
fn valid_json_and_toml_palettes_load() {
    let mut registry = ThemeRegistry::with_builtins();
    let json_id = registry
        .load_palette(FIXTURE_JSON, PaletteFormat::Json)
        .unwrap();
    assert_eq!(json_id, PaletteId("graphite-copy".into()));
    let toml_id = registry
        .load_palette(FIXTURE_TOML, PaletteFormat::Toml)
        .unwrap();
    assert_eq!(toml_id, PaletteId("tide-copy".into()));
    assert_eq!(registry.palettes().count(), 5);
    assert_eq!(registry.palette(&json_id).unwrap().name, "Graphite Copy");
    assert_eq!(registry.palette(&toml_id).unwrap().name, "Tide Copy");
    let graphite = registry.palette(&PaletteId::default()).unwrap();
    assert_eq!(registry.palette(&json_id).unwrap().light, graphite.light);
}

#[test]
fn unknown_fields_are_ignored() {
    let text = json_with(|value| {
        value["dark"]
            .as_object_mut()
            .unwrap()
            .insert("future/list".into(), json!([1, 2]));
    });
    let mut registry = ThemeRegistry::with_builtins();
    assert!(registry.load_palette(&text, PaletteFormat::Json).is_ok());
}

#[test]
fn oversized_source_is_rejected() {
    let mut too_large = FIXTURE_JSON.to_string();
    too_large.push_str(&" ".repeat(65_537 - too_large.len()));
    assert_eq!(too_large.len(), 65_537);
    let mut registry = ThemeRegistry::with_builtins();
    assert!(matches!(
        registry.load_palette(&too_large, PaletteFormat::Json),
        Err(PaletteError::TooLarge)
    ));

    let mut exactly = FIXTURE_JSON.to_string();
    exactly.push_str(&" ".repeat(65_536 - exactly.len()));
    assert_eq!(exactly.len(), 65_536);
    assert!(registry.load_palette(&exactly, PaletteFormat::Json).is_ok());
}

#[test]
fn malformed_source_is_rejected() {
    let mut registry = ThemeRegistry::with_builtins();
    assert!(matches!(
        registry.load_palette("{", PaletteFormat::Json),
        Err(PaletteError::Parse)
    ));
    assert!(matches!(
        registry.load_palette("id =", PaletteFormat::Toml),
        Err(PaletteError::Parse)
    ));
    let text = json_with(|value| {
        value.as_object_mut().unwrap().remove("name");
    });
    assert!(matches!(
        registry.load_palette(&text, PaletteFormat::Json),
        Err(PaletteError::Parse)
    ));
}

#[test]
fn missing_token_names_mode_and_token() {
    let text = json_with(|value| {
        value["dark"].as_object_mut().unwrap().remove("text/muted");
    });
    let mut registry = ThemeRegistry::with_builtins();
    assert!(matches!(
        registry.load_palette(&text, PaletteFormat::Json),
        Err(PaletteError::MissingToken {
            mode: ResolvedMode::Dark,
            token: "text/muted"
        })
    ));
}

#[test]
fn invalid_color_names_mode_and_token() {
    let mut registry = ThemeRegistry::with_builtins();
    for invalid in [json!("#fff"), json!(12)] {
        let text = json_with(|value| {
            value["light"]["accent/default"] = invalid.clone();
        });
        assert!(matches!(
            registry.load_palette(&text, PaletteFormat::Json),
            Err(PaletteError::InvalidColor {
                mode: ResolvedMode::Light,
                token: "accent/default"
            })
        ));
    }
}

#[test]
fn builtin_ids_are_reserved() {
    let text = json_with(|value| {
        value["id"] = json!("paper");
    });
    let mut registry = ThemeRegistry::with_builtins();
    assert!(matches!(
        registry.load_palette(&text, PaletteFormat::Json),
        Err(PaletteError::ReservedId)
    ));
    assert_eq!(registry.palettes().count(), 3);
}

#[test]
fn low_contrast_palette_is_rejected() {
    let text = json_with(|value| {
        value["dark"]["text/muted"] = json!("#333333");
    });
    let mut registry = ThemeRegistry::with_builtins();
    match registry.load_palette(&text, PaletteFormat::Json) {
        Err(PaletteError::Contrast { failures }) => {
            assert!(!failures.is_empty());
            for failure in failures {
                assert_eq!(failure.mode, ResolvedMode::Dark);
                assert_eq!(failure.foreground, "text/muted");
            }
        }
        other => panic!("unexpected result: {other:?}"),
    }
    assert!(
        registry
            .palette(&PaletteId("graphite-copy".into()))
            .is_none()
    );
}

#[test]
fn later_external_palette_replaces_earlier() {
    let first = json_with(|value| {
        value["name"] = json!("Graphite Copy");
    });
    let second = json_with(|value| {
        value["name"] = json!("Graphite Copy Two");
    });
    let mut registry = ThemeRegistry::with_builtins();
    assert!(registry.load_palette(&first, PaletteFormat::Json).is_ok());
    assert!(registry.load_palette(&second, PaletteFormat::Json).is_ok());
    assert_eq!(registry.palettes().count(), 4);
    assert_eq!(
        registry.palettes().last().unwrap().name,
        "Graphite Copy Two"
    );
}

#[test]
fn resolve_falls_back_to_graphite() {
    let registry = ThemeRegistry::with_builtins();
    let graphite = registry.palette(&PaletteId::default()).unwrap();
    for style in [StyleTheme::Precision, StyleTheme::Tactile] {
        for (appearance, mode) in [
            (AppearanceMode::System, ResolvedMode::Dark),
            (AppearanceMode::Light, ResolvedMode::Light),
            (AppearanceMode::Dark, ResolvedMode::Dark),
        ] {
            let mut preference = ThemePreference::default();
            preference.palette = PaletteId("missing".into());
            preference.style = style;
            preference.appearance = appearance;
            let theme = registry.resolve(&preference, None);
            assert_eq!(theme.palette, PaletteId::default());
            assert_eq!(theme.mode, mode);
            let raw = match mode {
                ResolvedMode::Light => &graphite.light,
                ResolvedMode::Dark => &graphite.dark,
            };
            assert_eq!(theme.colors.surface.canvas, raw.surface.canvas);
            assert_eq!(theme.colors.surface.raised, raw.surface.raised);
            assert_eq!(theme.colors.surface.node, raw.surface.node);
            assert_eq!(theme.colors.surface.scrim, raw.surface.scrim);
            assert_eq!(theme.colors.text, raw.text);
            assert_eq!(theme.colors.accent, raw.accent);
            assert_eq!(theme.colors.state, raw.state);
            assert_eq!(theme.colors.status, raw.status);
            assert_eq!(theme.colors.canvas, raw.canvas);
            assert_eq!(theme.colors.effect, raw.effect);
            assert_eq!(theme.colors.border.focus, raw.border.focus);
            assert_ne!(theme.colors.surface.panel, raw.surface.panel);
            assert_ne!(theme.colors.border.subtle, raw.border.subtle);
            let mut explicit = preference.clone();
            explicit.palette = PaletteId::default();
            assert_eq!(theme, registry.resolve(&explicit, None));
        }
    }
}

#[test]
fn resolve_uses_preference_and_system_mode() {
    let registry = ThemeRegistry::with_builtins();
    let mut preference = ThemePreference::default();
    preference.style = StyleTheme::Tactile;
    preference.palette = PaletteId("tide".into());
    preference.appearance = AppearanceMode::System;

    let light = registry.resolve(&preference, Some(ResolvedMode::Light));
    assert_eq!(light.mode, ResolvedMode::Light);
    assert_eq!(light.style_theme, StyleTheme::Tactile);
    assert_eq!(light.palette, PaletteId("tide".into()));

    let dark = registry.resolve(&preference, None);
    assert_eq!(dark.mode, ResolvedMode::Dark);
}

#[test]
fn public_types_are_send_sync() {
    fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<AppTheme>();
    assert_send_sync::<ColorPalette>();
    assert_send_sync::<ThemeRegistry>();
    assert_send_sync::<ThemePreference>();
    assert_send_sync::<StyleTokens>();
    assert_send_sync::<PaletteError>();
}
