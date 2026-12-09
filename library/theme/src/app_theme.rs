use crate::ColorTokens;
use crate::PaletteId;
use crate::ResolvedMode;
use crate::StyleTheme;
use crate::StyleTokens;
use crate::color::composite_over;
use crate::color::mix_srgb;
use crate::color::raise_contrast;
use crate::palette::ColorPalette;
use gpui_kit::BoxShadow;
use gpui_kit::Global;
use gpui_kit::Hsla;
use gpui_kit::Rgba;
use gpui_kit::point;
use gpui_kit::px;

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
        accent_override: Option<Rgba>,
    ) -> AppTheme {
        let mut colors = match mode {
            ResolvedMode::Light => palette.light.clone(),
            ResolvedMode::Dark => palette.dark.clone(),
        };
        if let Some(override_color) = accent_override {
            apply_accent_override(&mut colors, override_color, mode);
        }
        tracing::debug!(
            style = ?style,
            palette = %palette.id.0,
            mode = %mode,
            accent_override = accent_override.is_some(),
            "theme resolved"
        );
        AppTheme {
            style_theme: style,
            palette: palette.id.clone(),
            mode,
            style: StyleTokens::for_style(style).clone(),
            colors,
        }
    }

    pub fn accent_pressed(&self) -> Hsla {
        composite_over(self.colors.accent.hover, self.colors.state.pressed)
    }

    pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow> {
        let tokens = &self.style.elevation;
        let (blur, offset_y, spread) = match elevation {
            Elevation::Control => (tokens.control_blur, tokens.control_y, px(0.)),
            Elevation::Node => (tokens.node_blur, tokens.node_y, px(0.)),
            Elevation::Panel => (tokens.panel_blur, tokens.panel_y, tokens.panel_spread),
            Elevation::Popover => (tokens.popover_blur, tokens.popover_y, tokens.popover_spread),
        };
        let mut shadows = Vec::new();
        if blur != px(0.) || offset_y != px(0.) || spread != px(0.) {
            shadows.push(BoxShadow {
                color: self.colors.effect.shadow,
                offset: point(px(0.), offset_y),
                blur_radius: blur,
                spread_radius: spread,
                inset: false,
            });
        }
        if let Some(highlight) = self.top_highlight() {
            shadows.push(highlight);
        }
        shadows
    }

    pub fn top_highlight(&self) -> Option<BoxShadow> {
        let offset_y = self.style.highlight.offset_y;
        if offset_y == px(0.) {
            return None;
        }
        Some(BoxShadow {
            color: self.colors.effect.highlight,
            offset: point(px(0.), offset_y),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        })
    }
}

fn apply_accent_override(colors: &mut ColorTokens, color: Rgba, mode: ResolvedMode) {
    let color = color.alpha(1.);
    let accent: Hsla = color.into();
    colors.accent.default = accent;
    colors.accent.hover = match mode {
        ResolvedMode::Light => mix_srgb(
            color,
            Rgba {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            },
            0.8,
        ),
        ResolvedMode::Dark => mix_srgb(
            color,
            Rgba {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            },
            0.8,
        ),
    }
    .into();
    colors.accent.subtle = accent.alpha(match mode {
        ResolvedMode::Light => 0.10,
        ResolvedMode::Dark => 0.16,
    });
    colors.state.selected = accent.alpha(colors.state.selected.a);
    let surfaces = [
        colors.surface.panel,
        colors.surface.canvas,
        colors.surface.node,
        colors.surface.raised,
        colors.surface.sunken,
    ];
    colors.accent.text = raise_contrast(accent, &surfaces, 4.5, mode);
    colors.border.focus = raise_contrast(
        accent,
        &[colors.surface.panel, colors.surface.sunken],
        3.,
        mode,
    );
    colors.canvas.edge_active = raise_contrast(accent, &[colors.surface.canvas], 3., mode);
    colors.text.on_accent = on_accent(accent, colors.accent.hover, &colors.surface);
}

fn on_accent(default: Hsla, hover: Hsla, surfaces: &crate::SurfaceColors) -> Hsla {
    let score = |candidate: Hsla| {
        crate::color::contrast_ratio(candidate, default)
            .min(crate::color::contrast_ratio(candidate, hover))
    };
    let mut best = gpui_kit::white();
    let mut best_score = score(best);
    for candidate in [gpui_kit::black(), surfaces.canvas, surfaces.panel] {
        let candidate_score = score(candidate);
        if candidate_score > best_score {
            best = candidate;
            best_score = candidate_score;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::AppTheme;
    use super::Elevation;
    use super::ResolvedMode;
    use super::StyleTheme;
    use super::StyleTokens;
    use crate::color::contrast_ratio;
    use crate::color::hex_string;
    use crate::color::parse_hex_color;
    use crate::contrast::contrast_failures;
    use crate::palette::ColorPalette;
    use crate::palette::builtin_palettes;

    fn palette_by_id(id: &str) -> ColorPalette {
        builtin_palettes()
            .into_iter()
            .find(|palette| palette.id.0 == id)
            .unwrap()
    }

    fn override_colors() -> [gpui_kit::Rgba; 3] {
        ["#409eff", "#ffff00", "#000080"].map(|text| parse_hex_color(text).unwrap())
    }

    #[test]
    fn pressed_accents_match_reference_palette_composites() {
        for (id, light, dark) in [
            ("graphite", "#1b48c7", "#3b73dd"),
            ("paper", "#914221", "#e6a57f"),
            ("tide", "#453cbf", "#5e56df"),
        ] {
            let palette = palette_by_id(id);
            for (mode, expected) in [(ResolvedMode::Light, light), (ResolvedMode::Dark, dark)] {
                let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, None);
                assert_eq!(hex_string(theme.accent_pressed()), expected, "{id} {mode}");
                assert_eq!(theme.accent_pressed().a, 1.);
            }
        }
    }

    #[test]
    fn pressed_accent_respects_translucent_palette_colors() {
        let palette = palette_by_id("graphite");
        let mut theme =
            AppTheme::resolve(StyleTheme::Precision, &palette, ResolvedMode::Light, None);
        theme.colors.accent.hover = gpui_kit::hsla(0., 1., 0.5, 0.5);
        theme.colors.state.pressed = gpui_kit::hsla(2. / 3., 1., 0.5, 0.5);

        let pressed = theme.accent_pressed();
        assert_eq!(pressed.a, 0.75);
        assert_eq!(hex_string(pressed), "#5500aabf");
    }

    #[test]
    fn resolve_copies_tokens_without_override() {
        let palette = palette_by_id("graphite");
        let theme = AppTheme::resolve(StyleTheme::Precision, &palette, ResolvedMode::Dark, None);
        assert_eq!(theme.colors, palette.dark);
        assert_eq!(theme.style, *StyleTokens::for_style(StyleTheme::Precision));
        assert_eq!(theme.style_theme, StyleTheme::Precision);
        assert_eq!(theme.palette, palette.id);
        assert_eq!(theme.mode, ResolvedMode::Dark);
    }

    #[test]
    fn resolve_uses_style_parameter() {
        let palette = palette_by_id("graphite");
        let tactile = AppTheme::resolve(StyleTheme::Tactile, &palette, ResolvedMode::Light, None);
        assert_eq!(tactile.style, *StyleTokens::for_style(StyleTheme::Tactile));
        assert_eq!(tactile.style_theme, StyleTheme::Tactile);

        let precision =
            AppTheme::resolve(StyleTheme::Precision, &palette, ResolvedMode::Light, None);
        assert_eq!(
            precision.style,
            *StyleTokens::for_style(StyleTheme::Precision)
        );
        assert_eq!(precision.style_theme, StyleTheme::Precision);
    }

    #[test]
    fn accent_override_derives_family() {
        let palette = palette_by_id("graphite");
        let blue = parse_hex_color("#409eff").unwrap();
        for (mode, hover, subtle, selected) in [
            (ResolvedMode::Light, "#337ecc", "#409eff1a", "#409eff1f"),
            (ResolvedMode::Dark, "#66b1ff", "#409eff29", "#409eff33"),
        ] {
            let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, Some(blue));
            assert_eq!(hex_string(theme.colors.accent.default), "#409eff");
            assert_eq!(hex_string(theme.colors.accent.hover), hover);
            assert_eq!(hex_string(theme.colors.accent.subtle), subtle);
            assert_eq!(hex_string(theme.colors.state.selected), selected);
            assert_eq!(hex_string(theme.colors.text.on_accent), "#000000");
        }
    }

    #[test]
    fn accent_text_meets_contrast_on_every_surface() {
        for palette in builtin_palettes() {
            for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                for color in override_colors() {
                    let theme =
                        AppTheme::resolve(StyleTheme::Precision, &palette, mode, Some(color));
                    for surface in [
                        theme.colors.surface.panel,
                        theme.colors.surface.canvas,
                        theme.colors.surface.node,
                        theme.colors.surface.raised,
                        theme.colors.surface.sunken,
                    ] {
                        assert!(contrast_ratio(theme.colors.accent.text, surface) >= 4.5);
                    }
                }
            }
        }
    }

    #[test]
    fn override_contrast_report() {
        let mut lines = Vec::new();
        for color in override_colors() {
            for palette in builtin_palettes() {
                for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                    let theme =
                        AppTheme::resolve(StyleTheme::Precision, &palette, mode, Some(color));
                    assert_eq!(contrast_failures(&theme.colors, mode), Vec::new());
                    lines.push(format!(
                        "{} {} {} {} {} {} {}",
                        hex_string(color.into()),
                        palette.id.0,
                        mode,
                        hex_string(theme.colors.accent.text),
                        hex_string(theme.colors.border.focus),
                        hex_string(theme.colors.canvas.edge_active),
                        hex_string(theme.colors.text.on_accent),
                    ));
                }
            }
        }
        assert_eq!(lines.len(), 18);
        insta::assert_snapshot!(lines.join("\n"));
    }

    #[test]
    fn shadows_follow_style_and_palette() {
        let palette = palette_by_id("graphite");
        let mut report = String::new();
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let theme = AppTheme::resolve(style, &palette, ResolvedMode::Dark, None);
            for elevation in [
                Elevation::Control,
                Elevation::Node,
                Elevation::Panel,
                Elevation::Popover,
            ] {
                report.push_str(&format!("{style:?} {elevation:?}\n"));
                for shadow in theme.shadow(elevation) {
                    report.push_str(&format!(
                        "{} {} {} {} {} {}\n",
                        hex_string(shadow.color),
                        f32::from(shadow.offset.x),
                        f32::from(shadow.offset.y),
                        f32::from(shadow.blur_radius),
                        f32::from(shadow.spread_radius),
                        shadow.inset,
                    ));
                }
            }
        }
        insta::assert_snapshot!(report);

        let precision =
            AppTheme::resolve(StyleTheme::Precision, &palette, ResolvedMode::Dark, None);
        assert!(precision.shadow(Elevation::Panel).is_empty());
        assert!(precision.shadow(Elevation::Node).is_empty());
        assert!(precision.shadow(Elevation::Control).is_empty());
        let popover = precision.shadow(Elevation::Popover);
        assert_eq!(popover.len(), 1);
        assert_eq!(
            popover[0].offset,
            gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(4.))
        );
        assert_eq!(popover[0].blur_radius, gpui_kit::px(16.));
        assert_eq!(popover[0].spread_radius, gpui_kit::px(-4.));

        let tactile = AppTheme::resolve(StyleTheme::Tactile, &palette, ResolvedMode::Dark, None);
        for elevation in [
            Elevation::Control,
            Elevation::Node,
            Elevation::Panel,
            Elevation::Popover,
        ] {
            let shadows = tactile.shadow(elevation);
            assert_eq!(shadows.len(), 2);
            assert!(shadows[1].inset);
        }
    }

    #[test]
    fn top_highlight_absent_when_offset_zero() {
        let palette = palette_by_id("graphite");
        let precision =
            AppTheme::resolve(StyleTheme::Precision, &palette, ResolvedMode::Dark, None);
        assert!(precision.top_highlight().is_none());

        let tactile = AppTheme::resolve(StyleTheme::Tactile, &palette, ResolvedMode::Dark, None);
        let highlight = tactile.top_highlight().unwrap();
        assert!(highlight.inset);
        assert_eq!(highlight.offset.y, gpui_kit::px(1.));
        assert_eq!(highlight.color, tactile.colors.effect.highlight);
    }

    #[test]
    #[ignore = "timing check, run with --release"]
    fn resolve_stays_within_budget() {
        let palette = palette_by_id("graphite");
        let yellow = parse_hex_color("#ffff00").unwrap();
        let started = std::time::Instant::now();
        let mut total = 0.;
        for _ in 0..10_000 {
            let theme = AppTheme::resolve(
                StyleTheme::Precision,
                &palette,
                ResolvedMode::Light,
                Some(yellow),
            );
            total += theme.colors.accent.text.l;
        }
        std::hint::black_box(total);
        let average = started.elapsed() / 10_000;
        assert!(average < std::time::Duration::from_micros(50));
    }
}
