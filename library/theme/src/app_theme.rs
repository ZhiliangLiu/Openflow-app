use crate::ColorTokens;
use crate::PaletteId;
use crate::ResolvedMode;
use crate::StyleTheme;
use crate::StyleTokens;
use crate::palette::ColorPalette;
use gpui_kit::BoxShadow;
use gpui_kit::Global;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Elevation {
    Control,
    Node,
    Panel,
    Popover,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppTheme {
    pub style_theme: StyleTheme,
    pub palette: PaletteId,
    pub mode: ResolvedMode,
    pub style: StyleTokens,
    pub colors: ColorTokens,
}

impl Global for AppTheme {}

impl AppTheme {
    pub fn resolve(
        style: StyleTheme,
        palette: &ColorPalette,
        mode: ResolvedMode,
        accent_override: Option<gpui_kit::Rgba>,
    ) -> AppTheme {
        let _ = accent_override;
        AppTheme {
            style_theme: style,
            palette: palette.id.clone(),
            mode,
            style: StyleTokens::for_style(style).clone(),
            colors: match mode {
                ResolvedMode::Light => palette.light.clone(),
                ResolvedMode::Dark => palette.dark.clone(),
            },
        }
    }

    pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow> {
        let _ = elevation;
        Vec::new()
    }

    pub fn top_highlight(&self) -> Option<BoxShadow> {
        None
    }
}
