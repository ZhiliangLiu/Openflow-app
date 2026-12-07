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

pub(crate) const COLOR_TOKEN_NAMES: [&str; 30] = [
    "surface/canvas",
    "surface/panel",
    "surface/sunken",
    "surface/raised",
    "surface/node",
    "surface/scrim",
    "text/primary",
    "text/secondary",
    "text/muted",
    "text/on_accent",
    "border/default",
    "border/subtle",
    "border/focus",
    "accent/default",
    "accent/hover",
    "accent/subtle",
    "accent/text",
    "state/hover",
    "state/pressed",
    "state/selected",
    "status/success",
    "status/warning",
    "status/danger",
    "status/info",
    "canvas/grid",
    "canvas/edge",
    "canvas/edge_active",
    "canvas/port",
    "effect/shadow",
    "effect/highlight",
];

pub(crate) const BUILTIN_PALETTE_IDS: [&str; 3] = ["graphite", "paper", "tide"];

impl ColorTokens {
    pub(crate) fn from_values(values: [Hsla; 30]) -> ColorTokens {
        let [
            canvas,
            panel,
            sunken,
            raised,
            node,
            scrim,
            primary,
            secondary,
            muted,
            on_accent,
            border_default,
            border_subtle,
            focus,
            accent_default,
            accent_hover,
            accent_subtle,
            accent_text,
            state_hover,
            state_pressed,
            state_selected,
            success,
            warning,
            danger,
            info,
            grid,
            edge,
            edge_active,
            port,
            shadow,
            highlight,
        ] = values;
        ColorTokens {
            surface: SurfaceColors {
                canvas,
                panel,
                sunken,
                raised,
                node,
                scrim,
            },
            text: TextColors {
                primary,
                secondary,
                muted,
                on_accent,
            },
            border: BorderColors {
                default: border_default,
                subtle: border_subtle,
                focus,
            },
            accent: AccentColors {
                default: accent_default,
                hover: accent_hover,
                subtle: accent_subtle,
                text: accent_text,
            },
            state: StateColors {
                hover: state_hover,
                pressed: state_pressed,
                selected: state_selected,
            },
            status: StatusColors {
                success,
                warning,
                danger,
                info,
            },
            canvas: CanvasColors {
                grid,
                edge,
                edge_active,
                port,
            },
            effect: EffectColors { shadow, highlight },
        }
    }

    pub(crate) fn token(&self, name: &str) -> Option<Hsla> {
        Some(match name {
            "surface/canvas" => self.surface.canvas,
            "surface/panel" => self.surface.panel,
            "surface/sunken" => self.surface.sunken,
            "surface/raised" => self.surface.raised,
            "surface/node" => self.surface.node,
            "surface/scrim" => self.surface.scrim,
            "text/primary" => self.text.primary,
            "text/secondary" => self.text.secondary,
            "text/muted" => self.text.muted,
            "text/on_accent" => self.text.on_accent,
            "border/default" => self.border.default,
            "border/subtle" => self.border.subtle,
            "border/focus" => self.border.focus,
            "accent/default" => self.accent.default,
            "accent/hover" => self.accent.hover,
            "accent/subtle" => self.accent.subtle,
            "accent/text" => self.accent.text,
            "state/hover" => self.state.hover,
            "state/pressed" => self.state.pressed,
            "state/selected" => self.state.selected,
            "status/success" => self.status.success,
            "status/warning" => self.status.warning,
            "status/danger" => self.status.danger,
            "status/info" => self.status.info,
            "canvas/grid" => self.canvas.grid,
            "canvas/edge" => self.canvas.edge,
            "canvas/edge_active" => self.canvas.edge_active,
            "canvas/port" => self.canvas.port,
            "effect/shadow" => self.effect.shadow,
            "effect/highlight" => self.effect.highlight,
            _ => return None,
        })
    }
}

const GRAPHITE_LIGHT: [u32; 30] = [
    0xF3F3F3FF, 0xFFFFFFFF, 0xF7F7F7FF, 0xFFFFFFFF, 0xFFFFFFFF, 0x00000052, 0x1A1A1AFF, 0x525252FF,
    0x6B6B6BFF, 0xFFFFFFFF, 0xE0E0E0FF, 0xEBEBEBFF, 0x2563EBFF, 0x2563EBFF, 0x1D4ED8FF, 0x2563EB1A,
    0x1D4ED8FF, 0x0000000A, 0x00000014, 0x2563EB1F, 0x15803DFF, 0xB45309FF, 0xC81E1EFF, 0x2563EBFF,
    0xDADADAFF, 0x8A8A8AFF, 0x2563EBFF, 0x737373FF, 0x0000001F, 0xFFFFFFB3,
];

const GRAPHITE_DARK: [u32; 30] = [
    0x161616FF, 0x1E1E1EFF, 0x191919FF, 0x262626FF, 0x242424FF, 0x00000080, 0xEDEDEDFF, 0xA8A8A8FF,
    0x8F8F8FFF, 0xFFFFFFFF, 0x333333FF, 0x2A2A2AFF, 0x5B9BFFFF, 0x2F6FEBFF, 0x2563D9FF, 0x3B82F629,
    0x7DB1FFFF, 0xFFFFFF0D, 0xFFFFFF1A, 0x3B82F633, 0x4ADE80FF, 0xFBBF24FF, 0xF87171FF, 0x60A5FAFF,
    0x262626FF, 0x6E6E6EFF, 0x5B9BFFFF, 0x8F8F8FFF, 0x00000099, 0xFFFFFF14,
];

const PAPER_LIGHT: [u32; 30] = [
    0xF3EEE4FF, 0xFBF8F2FF, 0xF5F0E6FF, 0xFFFDF8FF, 0xFFFDF8FF, 0x2B231A52, 0x2B2520FF, 0x5E554BFF,
    0x73685BFF, 0xFFFFFFFF, 0xE3DACBFF, 0xECE5D8FF, 0xB4532AFF, 0xB4532AFF, 0x9A4522FF, 0xB4532A1A,
    0x9A4522FF, 0x2B23140A, 0x2B231414, 0xB4532A1F, 0x367033FF, 0x975A06FF, 0xB42318FF, 0x2F6B9AFF,
    0xE2D9C9FF, 0x8F8170FF, 0xB4532AFF, 0x73685BFF, 0x3A2A1424, 0xFFFFFFCC,
];

const PAPER_DARK: [u32; 30] = [
    0x1B1815FF, 0x23201CFF, 0x1E1B18FF, 0x2C2823FF, 0x2A2622FF, 0x0000008C, 0xEAE3D6FF, 0xB5AB9CFF,
    0x998F80FF, 0x1B1815FF, 0x3A342DFF, 0x2F2A25FF, 0xE39C73FF, 0xD98B5FFF, 0xE39C73FF, 0xD98B5F24,
    0xE6A27CFF, 0xFFF6E60D, 0xFFF6E61A, 0xD98B5F33, 0x8BC48AFF, 0xE0B35AFF, 0xEF8A7AFF, 0x8DB8DBFF,
    0x2A2622FF, 0x75695CFF, 0xE39C73FF, 0x998F80FF, 0x00000099, 0xFFF6E61A,
];

const TIDE_LIGHT: [u32; 30] = [
    0xEEF2F7FF, 0xF8FAFCFF, 0xF1F5F9FF, 0xFFFFFFFF, 0xFFFFFFFF, 0x0F172A52, 0x0F172AFF, 0x475569FF,
    0x5F6E82FF, 0xFFFFFFFF, 0xDCE3ECFF, 0xE7ECF2FF, 0x5B4FE0FF, 0x5B4FE0FF, 0x4A3FCCFF, 0x5B4FE01A,
    0x4A3FCCFF, 0x0F172A0A, 0x0F172A14, 0x5B4FE01F, 0x0F7B55FF, 0xA84E07FF, 0xD02A1EFF, 0x0B66C2FF,
    0xD5DDE8FF, 0x7D8DA3FF, 0x5B4FE0FF, 0x5F6E82FF, 0x0F172A1F, 0xFFFFFFB3,
];

const TIDE_DARK: [u32; 30] = [
    0x0E1320FF, 0x141A29FF, 0x111725FF, 0x1B2234FF, 0x192032FF, 0x0000008C, 0xE6EAF2FF, 0xA3AEC2FF,
    0x8592ABFF, 0xFFFFFFFF, 0x273047FF, 0x1F2739FF, 0xA6A0FFFF, 0x5F55EAFF, 0x5248DBFF, 0x7C74FF29,
    0xA6A0FFFF, 0xC8D2FF0D, 0xC8D2FF1A, 0x7C74FF33, 0x34D399FF, 0xFBBF24FF, 0xF87171FF, 0x60A5FAFF,
    0x1A2133FF, 0x56627EFF, 0xA6A0FFFF, 0x8592ABFF, 0x00000099, 0xC8D2FF14,
];

fn palette_from(id: &str, name: &str, light: [u32; 30], dark: [u32; 30]) -> ColorPalette {
    ColorPalette {
        id: PaletteId(id.into()),
        name: name.into(),
        light: ColorTokens::from_values(light.map(|value| gpui_kit::rgba(value).into())),
        dark: ColorTokens::from_values(dark.map(|value| gpui_kit::rgba(value).into())),
    }
}

pub(crate) fn builtin_palettes() -> [ColorPalette; 3] {
    let [graphite_id, paper_id, tide_id] = BUILTIN_PALETTE_IDS;
    [
        palette_from(graphite_id, "Graphite", GRAPHITE_LIGHT, GRAPHITE_DARK),
        palette_from(paper_id, "Paper", PAPER_LIGHT, PAPER_DARK),
        palette_from(tide_id, "Tide", TIDE_LIGHT, TIDE_DARK),
    ]
}

pub(crate) fn graphite() -> ColorPalette {
    let [graphite_id, _, _] = BUILTIN_PALETTE_IDS;
    palette_from(graphite_id, "Graphite", GRAPHITE_LIGHT, GRAPHITE_DARK)
}

#[cfg(test)]
mod tests {
    use super::BUILTIN_PALETTE_IDS;
    use super::COLOR_TOKEN_NAMES;
    use super::ColorTokens;
    use super::builtin_palettes;
    use crate::color::hex_string;
    use gpui_kit::Hsla;

    #[test]
    fn token_names_map_to_distinct_fields() {
        assert_eq!(COLOR_TOKEN_NAMES.len(), 30);
        for (index, name) in COLOR_TOKEN_NAMES.iter().enumerate() {
            for other in &COLOR_TOKEN_NAMES[index + 1..] {
                assert_ne!(name, other);
            }
        }
        let values: [Hsla; 30] =
            std::array::from_fn(|index| gpui_kit::hsla(index as f32 / 30., 0.5, 0.5, 1.));
        let tokens = ColorTokens::from_values(values);
        for (index, name) in COLOR_TOKEN_NAMES.iter().enumerate() {
            assert_eq!(tokens.token(name), Some(values[index]));
        }
        assert_eq!(tokens.token("surface/unknown"), None);
    }

    #[test]
    fn builtin_palettes_define_every_token() {
        let palettes = builtin_palettes();
        assert_eq!(palettes.len(), 3);
        for ((palette, id), name) in palettes
            .iter()
            .zip(BUILTIN_PALETTE_IDS)
            .zip(["Graphite", "Paper", "Tide"])
        {
            assert_eq!(palette.id.0, id);
            assert_eq!(palette.name, name);
            for tokens in [&palette.light, &palette.dark] {
                let count = COLOR_TOKEN_NAMES
                    .iter()
                    .filter(|token| tokens.token(token).is_some())
                    .count();
                assert_eq!(count, 30);
            }
        }
    }

    #[test]
    fn dark_surfaces_are_never_pure_black() {
        let black = gpui_kit::black();
        for (palette, canvas) in builtin_palettes()
            .iter()
            .zip(["#161616", "#1b1815", "#0e1320"])
        {
            let surfaces = [
                palette.dark.surface.canvas,
                palette.dark.surface.panel,
                palette.dark.surface.sunken,
                palette.dark.surface.raised,
                palette.dark.surface.node,
            ];
            for surface in surfaces {
                assert_ne!(surface, black);
            }
            assert_eq!(hex_string(palette.dark.surface.canvas), canvas);
        }
    }

    #[test]
    fn builtin_palette_values() {
        let mut lines = Vec::new();
        for palette in builtin_palettes() {
            for (mode, tokens) in [("light", &palette.light), ("dark", &palette.dark)] {
                for name in COLOR_TOKEN_NAMES {
                    let color = tokens.token(name).unwrap();
                    lines.push(format!(
                        "{} {mode} {name} {}",
                        palette.id.0,
                        hex_string(color)
                    ));
                }
            }
        }
        assert_eq!(lines.len(), 180);
        insta::assert_snapshot!(lines.join("\n"));
    }
}
