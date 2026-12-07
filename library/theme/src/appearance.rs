use serde::Deserialize;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode {
    System,
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedMode {
    Light,
    Dark,
}

impl std::fmt::Display for ResolvedMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            ResolvedMode::Light => "light",
            ResolvedMode::Dark => "dark",
        })
    }
}

impl AppearanceMode {
    pub fn resolve(self, system: Option<ResolvedMode>) -> ResolvedMode {
        match self {
            AppearanceMode::Light => ResolvedMode::Light,
            AppearanceMode::Dark => ResolvedMode::Dark,
            AppearanceMode::System => system.unwrap_or(ResolvedMode::Dark),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ThemePreference {
    pub style: crate::StyleTheme,
    pub palette: crate::PaletteId,
    pub appearance: AppearanceMode,
    #[serde(with = "crate::color::accent_hex")]
    pub accent_override: Option<gpui_kit::Rgba>,
}
