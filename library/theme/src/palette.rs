use gpui_kit::Hsla;
use serde::Deserialize;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaletteId(pub String);

impl Default for PaletteId {
    fn default() -> Self {
        PaletteId("graphite".into())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorPalette {
    pub id: PaletteId,
    pub name: String,
    pub light: ColorTokens,
    pub dark: ColorTokens,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorTokens {
    pub surface: SurfaceColors,
    pub text: TextColors,
    pub border: BorderColors,
    pub accent: AccentColors,
    pub state: StateColors,
    pub status: StatusColors,
    pub canvas: CanvasColors,
    pub effect: EffectColors,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceColors {
    pub canvas: Hsla,
    pub panel: Hsla,
    pub sunken: Hsla,
    pub raised: Hsla,
    pub node: Hsla,
    pub scrim: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextColors {
    pub primary: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub on_accent: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BorderColors {
    pub default: Hsla,
    pub subtle: Hsla,
    pub focus: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AccentColors {
    pub default: Hsla,
    pub hover: Hsla,
    pub subtle: Hsla,
    pub text: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StateColors {
    pub hover: Hsla,
    pub pressed: Hsla,
    pub selected: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatusColors {
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub info: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasColors {
    pub grid: Hsla,
    pub edge: Hsla,
    pub edge_active: Hsla,
    pub port: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectColors {
    pub shadow: Hsla,
    pub highlight: Hsla,
}
