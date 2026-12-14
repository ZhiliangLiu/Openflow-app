use crate::AppTheme;
use crate::ColorPalette;
use crate::ContrastFailure;
use crate::PaletteId;
use crate::ResolvedMode;
use crate::ThemePreference;
use crate::color::parse_hex_color;
use crate::contrast::contrast_failures;
use crate::palette::BUILTIN_PALETTE_IDS;
use crate::palette::COLOR_TOKEN_NAMES;
use crate::palette::ColorTokens;
use crate::palette::builtin_palettes;
use crate::palette::graphite;
use serde::Deserialize;
use serde::de::IgnoredAny;
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Clone, Copy, Debug)]
pub enum PaletteFormat {
    Json,
    Toml,
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PaletteError {
    #[error("palette source is too large")]
    TooLarge,
    #[error("palette source cannot be parsed")]
    Parse,
    #[error("missing token {mode}:{token}")]
    MissingToken {
        mode: ResolvedMode,
        token: &'static str,
    },
    #[error("invalid color {mode}:{token}")]
    InvalidColor {
        mode: ResolvedMode,
        token: &'static str,
    },
    #[error("palette id is reserved")]
    ReservedId,
    #[error("palette fails contrast checks")]
    Contrast { failures: Vec<ContrastFailure> },
}

impl PaletteError {
    fn reason(&self) -> &'static str {
        match self {
            PaletteError::TooLarge => "too_large",
            PaletteError::Parse => "parse",
            PaletteError::MissingToken { .. } => "missing_token",
            PaletteError::InvalidColor { .. } => "invalid_color",
            PaletteError::ReservedId => "reserved_id",
            PaletteError::Contrast { .. } => "contrast",
        }
    }
}

pub struct ThemeRegistry {
    palettes: Vec<ColorPalette>,
}

impl ThemeRegistry {
    pub fn with_builtins() -> ThemeRegistry {
        ThemeRegistry {
            palettes: builtin_palettes().to_vec(),
        }
    }

    pub fn load_palette(
        &mut self,
        source: &str,
        format: PaletteFormat,
    ) -> Result<PaletteId, PaletteError> {
        if source.len() > 65_536 {
            let error = PaletteError::TooLarge;
            reject_without_id(&error);
            return Err(error);
        }
        let parsed = match format {
            PaletteFormat::Json => serde_json::from_str::<PaletteSource>(source).map_err(|_| ()),
            PaletteFormat::Toml => toml::from_str::<PaletteSource>(source).map_err(|_| ()),
        };
        let parsed = match parsed {
            Ok(parsed) => parsed,
            Err(_) => {
                let error = PaletteError::Parse;
                reject_without_id(&error);
                return Err(error);
            }
        };
        let id = parsed.id;
        if id.trim().is_empty() {
            let error = PaletteError::Parse;
            reject_without_id(&error);
            return Err(error);
        }
        if parsed.name.trim().is_empty() {
            let error = PaletteError::Parse;
            reject_with_id(&id, &error, 0);
            return Err(error);
        }
        if BUILTIN_PALETTE_IDS.contains(&id.as_str()) {
            let error = PaletteError::ReservedId;
            reject_with_id(&id, &error, 0);
            return Err(error);
        }
        let light = match tokens_from_map(&parsed.light, ResolvedMode::Light) {
            Ok(tokens) => tokens,
            Err(error) => {
                reject_with_id(&id, &error, 0);
                return Err(error);
            }
        };
        let dark = match tokens_from_map(&parsed.dark, ResolvedMode::Dark) {
            Ok(tokens) => tokens,
            Err(error) => {
                reject_with_id(&id, &error, 0);
                return Err(error);
            }
        };
        let mut failures = contrast_failures(&light, ResolvedMode::Light);
        failures.extend(contrast_failures(&dark, ResolvedMode::Dark));
        if !failures.is_empty() {
            let count = failures.len();
            let error = PaletteError::Contrast { failures };
            reject_with_id(&id, &error, count);
            return Err(error);
        }
        let palette = ColorPalette {
            id: PaletteId(id.clone()),
            name: parsed.name,
            light,
            dark,
        };
        let replaced = match self.palettes.iter_mut().find(|palette| palette.id.0 == id) {
            Some(existing) => {
                *existing = palette;
                true
            }
            None => {
                self.palettes.push(palette);
                false
            }
        };
        tracing::debug!(palette_id = %id, replaced, "palette loaded");
        Ok(PaletteId(id))
    }

    pub fn palette(&self, id: &PaletteId) -> Option<&ColorPalette> {
        self.palettes.iter().find(|palette| &palette.id == id)
    }

    pub fn palettes(&self) -> impl Iterator<Item = &ColorPalette> {
        self.palettes.iter()
    }

    pub fn resolve(&self, preference: &ThemePreference, system: Option<ResolvedMode>) -> AppTheme {
        let mode = preference.appearance.resolve(system);
        let fallback;
        let palette = match self.palette(&preference.palette) {
            Some(palette) => palette,
            None => {
                tracing::warn!(
                    palette_id = %preference.palette.0,
                    fallback = "graphite",
                    "palette not registered"
                );
                match self.palette(&PaletteId::default()) {
                    Some(palette) => palette,
                    None => {
                        fallback = graphite();
                        &fallback
                    }
                }
            }
        };
        AppTheme::resolve(preference.style, palette, mode, preference.accent_override)
    }
}

fn reject_without_id(error: &PaletteError) {
    tracing::warn!(reason = error.reason(), count = 0_u64, "palette rejected");
}

fn reject_with_id(id: &str, error: &PaletteError, failures: usize) {
    tracing::warn!(
        palette_id = %id,
        reason = error.reason(),
        count = failures as u64,
        "palette rejected"
    );
}

fn tokens_from_map(
    map: &BTreeMap<String, TokenValue>,
    mode: ResolvedMode,
) -> Result<ColorTokens, PaletteError> {
    let mut values = [gpui_kit::black(); 30];
    for (slot, name) in values.iter_mut().zip(COLOR_TOKEN_NAMES) {
        let value = map
            .get(name)
            .ok_or(PaletteError::MissingToken { mode, token: name })?;
        let text = match value {
            TokenValue::Text(text) => text,
            TokenValue::Other(_) => {
                return Err(PaletteError::InvalidColor { mode, token: name });
            }
        };
        *slot = parse_hex_color(text)
            .ok_or(PaletteError::InvalidColor { mode, token: name })?
            .into();
    }
    Ok(ColorTokens::from_values(values))
}

#[derive(Deserialize)]
struct PaletteSource {
    id: String,
    name: String,
    light: BTreeMap<String, TokenValue>,
    dark: BTreeMap<String, TokenValue>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TokenValue {
    Text(String),
    Other(IgnoredAny),
}
