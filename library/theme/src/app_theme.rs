use crate::ColorTokens;
use crate::PaletteId;
use crate::ResolvedMode;
use crate::StyleTheme;
use crate::StyleTokens;
use crate::TypographyRole;
use crate::color::composite_over;
use crate::color::mix_srgb;
use crate::color::raise_contrast;
use crate::palette::ColorPalette;
use gpui_kit::App;
use gpui_kit::Background;
use gpui_kit::BoxShadow;
use gpui_kit::Global;
use gpui_kit::Hsla;
use gpui_kit::Pixels;
use gpui_kit::Rgba;
use gpui_kit::checkerboard;
use gpui_kit::hsla;
use gpui_kit::linear_color_stop;
use gpui_kit::linear_gradient;
use gpui_kit::px;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Elevation {
    Control,
    Node,
    Panel,
    Popover,
    Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Text,
    Language,
    Image,
    Video,
    Audio,
    Tool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interaction {
    Rest,
    Hover,
    Pressed,
    Selected,
    SelectedHover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusRingPlacement {
    Outset,
    Inset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaBackdrop {
    Dark,
    Light,
    Gray,
    Checker,
}

const MEDIA_LIGHT: Hsla = hsla(0., 0., 0.96, 1.);

#[derive(Clone, Copy)]
struct CuratedCoverStop {
    from_hue: f32,
    to_hue: f32,
    accent_hue: f32,
    angle: f32,
    light_saturation: f32,
    light_from: f32,
    light_to: f32,
    dark_saturation: f32,
    dark_from: f32,
    dark_to: f32,
}

const CURATED_COVER_STOPS: [CuratedCoverStop; 12] = [
    CuratedCoverStop {
        from_hue: 22.,
        to_hue: 36.,
        accent_hue: 16.,
        angle: 135.,
        light_saturation: 0.40,
        light_from: 0.87,
        light_to: 0.77,
        dark_saturation: 0.34,
        dark_from: 0.23,
        dark_to: 0.14,
    },
    CuratedCoverStop {
        from_hue: 218.,
        to_hue: 242.,
        accent_hue: 38.,
        angle: 145.,
        light_saturation: 0.38,
        light_from: 0.88,
        light_to: 0.78,
        dark_saturation: 0.42,
        dark_from: 0.22,
        dark_to: 0.13,
    },
    CuratedCoverStop {
        from_hue: 164.,
        to_hue: 190.,
        accent_hue: 176.,
        angle: 130.,
        light_saturation: 0.26,
        light_from: 0.88,
        light_to: 0.79,
        dark_saturation: 0.28,
        dark_from: 0.21,
        dark_to: 0.13,
    },
    CuratedCoverStop {
        from_hue: 342.,
        to_hue: 14.,
        accent_hue: 348.,
        angle: 140.,
        light_saturation: 0.32,
        light_from: 0.89,
        light_to: 0.80,
        dark_saturation: 0.34,
        dark_from: 0.22,
        dark_to: 0.13,
    },
    CuratedCoverStop {
        from_hue: 264.,
        to_hue: 230.,
        accent_hue: 256.,
        angle: 150.,
        light_saturation: 0.34,
        light_from: 0.88,
        light_to: 0.79,
        dark_saturation: 0.36,
        dark_from: 0.22,
        dark_to: 0.14,
    },
    CuratedCoverStop {
        from_hue: 34.,
        to_hue: 18.,
        accent_hue: 28.,
        angle: 125.,
        light_saturation: 0.42,
        light_from: 0.87,
        light_to: 0.76,
        dark_saturation: 0.36,
        dark_from: 0.22,
        dark_to: 0.13,
    },
    CuratedCoverStop {
        from_hue: 198.,
        to_hue: 218.,
        accent_hue: 204.,
        angle: 135.,
        light_saturation: 0.34,
        light_from: 0.88,
        light_to: 0.78,
        dark_saturation: 0.38,
        dark_from: 0.21,
        dark_to: 0.13,
    },
    CuratedCoverStop {
        from_hue: 292.,
        to_hue: 326.,
        accent_hue: 312.,
        angle: 145.,
        light_saturation: 0.28,
        light_from: 0.89,
        light_to: 0.80,
        dark_saturation: 0.30,
        dark_from: 0.22,
        dark_to: 0.14,
    },
    CuratedCoverStop {
        from_hue: 148.,
        to_hue: 172.,
        accent_hue: 158.,
        angle: 140.,
        light_saturation: 0.24,
        light_from: 0.88,
        light_to: 0.79,
        dark_saturation: 0.26,
        dark_from: 0.20,
        dark_to: 0.12,
    },
    CuratedCoverStop {
        from_hue: 12.,
        to_hue: 344.,
        accent_hue: 18.,
        angle: 135.,
        light_saturation: 0.36,
        light_from: 0.88,
        light_to: 0.78,
        dark_saturation: 0.34,
        dark_from: 0.22,
        dark_to: 0.13,
    },
    CuratedCoverStop {
        from_hue: 234.,
        to_hue: 266.,
        accent_hue: 244.,
        angle: 155.,
        light_saturation: 0.36,
        light_from: 0.87,
        light_to: 0.77,
        dark_saturation: 0.40,
        dark_from: 0.22,
        dark_to: 0.13,
    },
    CuratedCoverStop {
        from_hue: 184.,
        to_hue: 208.,
        accent_hue: 36.,
        angle: 128.,
        light_saturation: 0.30,
        light_from: 0.88,
        light_to: 0.78,
        dark_saturation: 0.32,
        dark_from: 0.21,
        dark_to: 0.13,
    },
];

#[derive(Clone, Debug, PartialEq)]
pub struct AppTheme {
    pub style_theme: StyleTheme,
    pub palette: PaletteId,
    pub mode: ResolvedMode,
    pub style: StyleTokens,
    pub colors: ColorTokens,
}

impl Global for AppTheme {}

#[derive(Clone, Debug, PartialEq)]
pub struct SharedAppTheme(Arc<AppTheme>);

impl Global for SharedAppTheme {}

impl SharedAppTheme {
    pub fn new(theme: AppTheme) -> Self {
        Self(Arc::new(theme))
    }

    pub fn get(cx: &App) -> Arc<AppTheme> {
        if let Some(shared) = cx.try_global::<Self>() {
            Arc::clone(&shared.0)
        } else {
            Arc::new(cx.global::<AppTheme>().clone())
        }
    }

    pub fn try_get(cx: &App) -> Option<Arc<AppTheme>> {
        if let Some(shared) = cx.try_global::<Self>() {
            Some(Arc::clone(&shared.0))
        } else {
            cx.try_global::<AppTheme>().cloned().map(Arc::new)
        }
    }

    pub fn theme(&self) -> &Arc<AppTheme> {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThemeRevisions {
    color_revision: u64,
    metric_revision: u64,
}

impl Global for ThemeRevisions {}

impl ThemeRevisions {
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    pub fn color_revision(self) -> u64 {
        self.color_revision
    }

    pub fn metric_revision(self) -> u64 {
        self.metric_revision
    }
}

impl AppTheme {
    pub fn shared(cx: &App) -> Arc<AppTheme> {
        SharedAppTheme::get(cx)
    }

    pub fn try_shared(cx: &App) -> Option<Arc<AppTheme>> {
        SharedAppTheme::try_get(cx)
    }

    pub fn install_global(theme: AppTheme, cx: &mut App) {
        let mut revisions = cx
            .try_global::<ThemeRevisions>()
            .copied()
            .unwrap_or_default();
        if let Some(previous) = cx.try_global::<SharedAppTheme>() {
            if previous.0.colors != theme.colors
                || previous.0.mode != theme.mode
                || previous.0.palette != theme.palette
            {
                revisions.color_revision = revisions.color_revision.saturating_add(1);
            }
            if previous.0.style != theme.style || previous.0.style_theme != theme.style_theme {
                revisions.metric_revision = revisions.metric_revision.saturating_add(1);
            }
        } else {
            revisions.color_revision = 1;
            revisions.metric_revision = 1;
        }
        cx.set_global(revisions);
        let shared = Arc::new(theme.clone());
        cx.set_global(theme);
        cx.set_global(SharedAppTheme(shared));
    }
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
        derive_surface_hierarchy(&mut colors, mode);
        if let Some(override_color) = accent_override {
            apply_accent_override(&mut colors, override_color, mode);
        }
        AppTheme {
            style_theme: style,
            palette: palette.id.clone(),
            mode,
            style: StyleTokens::for_style(style).clone(),
            colors,
        }
    }

    pub fn accent_pressed(&self) -> Hsla {
        self.state_layer(self.colors.accent.hover, Interaction::Pressed)
    }

    pub fn font_family(&self, role: TypographyRole) -> &'static str {
        self.style.typography(role, self.style.default_size).family
    }

    pub fn border_strong(&self) -> Hsla {
        let weight = match self.mode {
            ResolvedMode::Light => 0.65,
            ResolvedMode::Dark => 0.615,
        };
        mix_srgb(
            self.colors.border.default.into(),
            self.colors.text.muted.into(),
            weight,
        )
        .into()
    }

    pub fn border_control(&self) -> Hsla {
        let weight = match self.mode {
            ResolvedMode::Light => 0.25,
            ResolvedMode::Dark => 0.234,
        };
        let base = mix_srgb(
            self.colors.border.default.into(),
            self.colors.text.muted.into(),
            weight,
        )
        .into();
        raise_contrast(
            base,
            &[
                self.colors.surface.sunken,
                self.colors.surface.panel,
                self.colors.surface.raised,
            ],
            3.0,
            self.mode,
        )
    }

    pub fn border_hairline(&self) -> Hsla {
        self.colors.text.primary.alpha(match self.mode {
            ResolvedMode::Light => 0.07,
            ResolvedMode::Dark => 0.08,
        })
    }

    pub fn accent_glow(&self) -> Hsla {
        self.colors.accent.default.alpha(0.14)
    }

    pub fn scrim_soft(&self) -> Hsla {
        self.colors.surface.scrim.opacity(0.6)
    }

    pub fn transparent(&self) -> Hsla {
        self.colors.surface.panel.alpha(0.)
    }

    pub fn surface_tint(&self, color: Hsla) -> Hsla {
        color.alpha(match self.mode {
            ResolvedMode::Light => 0.10,
            ResolvedMode::Dark => 0.16,
        })
    }

    pub fn danger_surface(&self) -> Hsla {
        self.surface_tint(self.colors.status.danger)
    }

    pub fn category(&self, category: Category) -> Hsla {
        let hue = match category {
            Category::Text => return self.colors.text.secondary,
            Category::Language => 245.,
            Category::Image => 36.,
            Category::Video => 345.,
            Category::Audio => 176.,
            Category::Tool => 275.,
        };
        let (saturation, lightness) = match self.mode {
            ResolvedMode::Light => (0.55, 0.45),
            ResolvedMode::Dark => (0.60, 0.68),
        };
        hsla(hue / 360., saturation, lightness, 1.)
    }

    pub fn state_layer(&self, base: Hsla, state: Interaction) -> Hsla {
        let tokens = &self.colors.state;
        match state {
            Interaction::Rest => base,
            Interaction::Hover => composite_over(base, tokens.hover),
            Interaction::Pressed => composite_over(base, tokens.pressed),
            Interaction::Selected => composite_over(base, tokens.selected),
            Interaction::SelectedHover => {
                composite_over(composite_over(base, tokens.selected), tokens.hover)
            }
        }
    }

    pub fn focus_ring(&self, placement: FocusRingPlacement, gap: Hsla) -> Vec<BoxShadow> {
        let width = self.style.focus_ring_width();
        let focus = BoxShadow::new(px(0.), px(0.), self.colors.border.focus);
        match placement {
            FocusRingPlacement::Outset => vec![
                focus.spread_radius(width * 2.),
                BoxShadow::new(px(0.), px(0.), gap).spread_radius(width),
            ],
            FocusRingPlacement::Inset => vec![focus.spread_radius(width).inset()],
        }
    }

    pub fn shadow(&self, elevation: Elevation) -> Vec<BoxShadow> {
        self.elevation_shadow(elevation)
            .into_iter()
            .chain(self.top_highlight())
            .collect()
    }

    pub fn floating_shadow(&self, elevation: Elevation) -> Vec<BoxShadow> {
        let highlight = match self.mode {
            ResolvedMode::Light => self.top_highlight(),
            ResolvedMode::Dark => Some(self.highlight(px(1.))),
        };
        self.elevation_shadow(elevation)
            .into_iter()
            .chain(highlight)
            .collect()
    }

    fn elevation_shadow(&self, elevation: Elevation) -> Option<BoxShadow> {
        let tokens = &self.style.elevation;
        let (blur, offset_y, spread) = match elevation {
            Elevation::Control => (tokens.control_blur, tokens.control_y, px(0.)),
            Elevation::Node => (tokens.node_blur, tokens.node_y, px(0.)),
            Elevation::Panel => (tokens.panel_blur, tokens.panel_y, tokens.panel_spread),
            Elevation::Popover => (tokens.popover_blur, tokens.popover_y, tokens.popover_spread),
            Elevation::Overlay => (tokens.overlay_blur, tokens.overlay_y, tokens.overlay_spread),
        };
        (blur != px(0.) || offset_y != px(0.) || spread != px(0.)).then(|| {
            BoxShadow::new(px(0.), offset_y, self.colors.effect.shadow)
                .blur_radius(blur)
                .spread_radius(spread)
        })
    }

    pub fn top_highlight(&self) -> Option<BoxShadow> {
        let offset_y = self.style.highlight.offset_y;
        (offset_y != px(0.)).then(|| self.highlight(offset_y))
    }

    fn highlight(&self, offset_y: Pixels) -> BoxShadow {
        BoxShadow::new(px(0.), offset_y, self.colors.effect.highlight).inset()
    }

    pub fn cover_gradient(&self, seed: u64) -> Background {
        let hue = (seed % 360) as f32;
        let separation = (28 + (seed / 360) % 17) as f32;
        let (saturation, from_lightness, to_lightness) = match self.mode {
            ResolvedMode::Light => (0.45, 0.82, 0.72),
            ResolvedMode::Dark => (0.40, 0.30, 0.22),
        };
        let from = hsla(hue / 360., saturation, from_lightness, 1.);
        let to = hsla(
            (hue + separation) % 360. / 360.,
            saturation,
            to_lightness,
            1.,
        );
        gradient(135., from, to)
    }

    pub fn home_background(&self) -> Hsla {
        match self.mode {
            ResolvedMode::Light => mix_srgb(
                self.colors.surface.panel.into(),
                self.colors.surface.canvas.into(),
                0.65,
            )
            .into(),
            ResolvedMode::Dark => mix_srgb(
                self.colors.surface.raised.into(),
                self.colors.surface.canvas.into(),
                0.20,
            )
            .into(),
        }
    }

    pub fn hero_wash(&self) -> [Background; 2] {
        let accent = self.colors.accent.default;
        let language = self.category(Category::Language);
        [
            gradient(160., accent.alpha(0.08), accent.alpha(0.)),
            gradient(220., language.alpha(0.06), language.alpha(0.)),
        ]
    }

    pub fn accent_gradient(&self) -> Background {
        let accent = self.colors.accent.default;
        let end = mix_srgb(accent.into(), self.category(Category::Language).into(), 0.5);
        gradient(135., accent, end.into())
    }

    pub fn curated_cover_gradient(&self, seed: u64) -> Background {
        let stop = CURATED_COVER_STOPS[(seed as usize) % CURATED_COVER_STOPS.len()];
        let (from, to) = match self.mode {
            ResolvedMode::Light => (
                hsla(
                    stop.from_hue / 360.,
                    stop.light_saturation,
                    stop.light_from,
                    1.,
                ),
                hsla(stop.to_hue / 360., stop.light_saturation, stop.light_to, 1.),
            ),
            ResolvedMode::Dark => (
                hsla(
                    stop.from_hue / 360.,
                    stop.dark_saturation,
                    stop.dark_from,
                    1.,
                ),
                hsla(stop.to_hue / 360., stop.dark_saturation, stop.dark_to, 1.),
            ),
        };
        gradient(stop.angle, from, to)
    }

    pub fn curated_cover_accent(&self, seed: u64) -> Hsla {
        let stop = CURATED_COVER_STOPS[(seed as usize) % CURATED_COVER_STOPS.len()];
        match self.mode {
            ResolvedMode::Light => hsla(stop.accent_hue / 360., 0.56, 0.46, 1.),
            ResolvedMode::Dark => hsla(stop.accent_hue / 360., 0.68, 0.68, 1.),
        }
    }

    pub fn hero_atmosphere(&self) -> [Background; 3] {
        let accent = self.colors.accent.default;
        let language = self.category(Category::Language);
        let warm = self.category(Category::Image);
        let (primary_alpha, secondary_alpha, warm_alpha) = match self.mode {
            ResolvedMode::Light => (0.11, 0.07, 0.04),
            ResolvedMode::Dark => (0.16, 0.11, 0.05),
        };
        [
            gradient(150., accent.alpha(primary_alpha), accent.alpha(0.)),
            gradient(215., language.alpha(secondary_alpha), language.alpha(0.)),
            gradient(325., warm.alpha(warm_alpha), warm.alpha(0.)),
        ]
    }

    pub fn cover_scrim(&self) -> Background {
        let base = self.colors.surface.panel;
        let bottom_alpha = match self.mode {
            ResolvedMode::Light => 0.78,
            ResolvedMode::Dark => 0.72,
        };
        gradient(180., base.alpha(0.), base.alpha(bottom_alpha))
    }

    pub fn canvas_fade(&self, angle: f32) -> Background {
        let base = self.colors.surface.canvas;
        gradient(angle, base, base.alpha(0.))
    }

    pub fn cover_top_scrim(&self) -> Background {
        let base = self.colors.surface.panel;
        let top_alpha = match self.mode {
            ResolvedMode::Light => 0.82,
            ResolvedMode::Dark => 0.86,
        };
        gradient(0., base.alpha(0.), base.alpha(top_alpha))
    }

    pub fn composer_focus_shadow(&self, surface: Hsla) -> Vec<BoxShadow> {
        let mut shadows = self.focus_ring(FocusRingPlacement::Inset, surface);
        shadows.push(
            BoxShadow::new(px(0.), px(0.), self.accent_glow())
                .blur_radius(px(20.))
                .spread_radius(px(2.)),
        );
        shadows
    }

    pub fn media_backdrop(&self, backdrop: MediaBackdrop) -> Background {
        match backdrop {
            MediaBackdrop::Dark => hsla(0., 0., 0.08, 1.).into(),
            MediaBackdrop::Light => MEDIA_LIGHT.into(),
            MediaBackdrop::Gray => hsla(0., 0., 0.46, 1.).into(),
            MediaBackdrop::Checker => self.media_checker(12.),
        }
    }

    pub fn media_checker(&self, size: f32) -> Background {
        let lightness = match self.mode {
            ResolvedMode::Light => 0.86,
            ResolvedMode::Dark => 0.26,
        };
        checkerboard(hsla(0., 0., lightness, 1.), size)
    }

    pub fn media_checker_base(&self) -> Background {
        match self.mode {
            ResolvedMode::Light => MEDIA_LIGHT,
            ResolvedMode::Dark => hsla(0., 0., 0.20, 1.),
        }
        .into()
    }
}

fn derive_surface_hierarchy(colors: &mut ColorTokens, mode: ResolvedMode) {
    let panel: Hsla = mix_srgb(
        colors.surface.panel.into(),
        colors.surface.canvas.into(),
        0.60,
    )
    .into();
    colors.surface.panel = panel;
    colors.border.subtle = mix_srgb(colors.border.subtle.into(), panel.into(), 0.75).into();
    match mode {
        ResolvedMode::Light => {}
        ResolvedMode::Dark => {
            colors.surface.sunken = mix_srgb(
                colors.surface.sunken.into(),
                colors.surface.canvas.into(),
                0.50,
            )
            .into();
            colors.border.default =
                mix_srgb(colors.border.default.into(), panel.into(), 0.75).into();
        }
    }
    colors.border.focus = raise_contrast(
        colors.border.focus,
        &[colors.surface.panel, colors.surface.sunken],
        3.0,
        mode,
    );
}

fn gradient(angle: f32, from: Hsla, to: Hsla) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(from, 0.),
        linear_color_stop(to, 1.),
    )
}

fn apply_accent_override(colors: &mut ColorTokens, color: Rgba, mode: ResolvedMode) {
    let color = color.alpha(1.);
    let accent: Hsla = color.into();
    colors.accent.default = accent;
    let darkened: Hsla = mix_srgb(
        color,
        Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 1.,
        },
        0.8,
    )
    .into();
    let lightened: Hsla = mix_srgb(
        color,
        Rgba {
            r: 1.,
            g: 1.,
            b: 1.,
            a: 1.,
        },
        0.8,
    )
    .into();
    let (preferred_hover, fallback_hover) = match mode {
        ResolvedMode::Light => (darkened, lightened),
        ResolvedMode::Dark => (lightened, darkened),
    };
    let (hover, on_accent_color) = {
        let candidate = on_accent(accent, preferred_hover, &colors.surface);
        let preferred_score = crate::color::contrast_ratio(candidate, accent)
            .min(crate::color::contrast_ratio(candidate, preferred_hover));
        if preferred_score >= 4.5 {
            (preferred_hover, candidate)
        } else {
            let fallback_candidate = on_accent(accent, fallback_hover, &colors.surface);
            let fallback_score = crate::color::contrast_ratio(fallback_candidate, accent).min(
                crate::color::contrast_ratio(fallback_candidate, fallback_hover),
            );
            if fallback_score > preferred_score {
                (fallback_hover, fallback_candidate)
            } else {
                (preferred_hover, candidate)
            }
        }
    };
    colors.accent.hover = hover;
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
    colors.text.on_accent = on_accent_color;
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
    use super::Category;
    use super::Elevation;
    use super::FocusRingPlacement;
    use super::Interaction;
    use super::MediaBackdrop;
    use super::ResolvedMode;
    use super::StyleTheme;
    use super::StyleTokens;
    use super::gradient;
    use super::mix_srgb;
    use crate::color::composite_over;
    use crate::color::contrast_ratio;
    use crate::color::hex_string;
    use crate::color::parse_hex_color;
    use crate::contrast::contrast_failures;
    use crate::palette::ColorPalette;
    use crate::palette::builtin_palettes;
    use gpui_kit::BoxShadow;
    use gpui_kit::Hsla;
    use gpui_kit::Rgba;
    use gpui_kit::checkerboard;
    use gpui_kit::hsla;
    use gpui_kit::px;

    const CATEGORIES: [Category; 6] = [
        Category::Text,
        Category::Language,
        Category::Image,
        Category::Video,
        Category::Audio,
        Category::Tool,
    ];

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
    fn border_control_meets_three_to_one_on_all_surfaces() {
        for (id, light, dark) in [
            ("graphite", "#888888", "#787878"),
            ("paper", "#8f8577", "#81786b"),
            ("tide", "#7e8b9d", "#6e7a92"),
        ] {
            let palette = palette_by_id(id);
            for (mode, expected) in [(ResolvedMode::Light, light), (ResolvedMode::Dark, dark)] {
                let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, None);
                assert_eq!(hex_string(theme.border_control()), expected, "{id} {mode}");
                for surface in [
                    theme.colors.surface.sunken,
                    theme.colors.surface.panel,
                    theme.colors.surface.raised,
                ] {
                    assert!(
                        contrast_ratio(theme.border_control(), surface) >= 3.0,
                        "{id} {mode}"
                    );
                }
            }
        }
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
    fn resolve_derives_hierarchy_while_preserving_palette_identity() {
        let palette = palette_by_id("graphite");
        let theme = AppTheme::resolve(StyleTheme::Precision, &palette, ResolvedMode::Dark, None);
        let raw = &palette.dark;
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
        assert_ne!(theme.colors.surface.sunken, raw.surface.sunken);
        assert_ne!(theme.colors.border.default, raw.border.default);
        assert_ne!(theme.colors.border.subtle, raw.border.subtle);
        assert_eq!(theme.style, *StyleTokens::for_style(StyleTheme::Precision));
        assert_eq!(theme.style_theme, StyleTheme::Precision);
        assert_eq!(theme.palette, palette.id);
        assert_eq!(theme.mode, ResolvedMode::Dark);
    }

    #[test]
    fn resolved_surface_hierarchy_recedes_chrome_and_keeps_raised_distinct() {
        for palette in builtin_palettes() {
            for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, None);
                let raw = match mode {
                    ResolvedMode::Light => &palette.light,
                    ResolvedMode::Dark => &palette.dark,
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
                assert!(
                    contrast_ratio(theme.colors.surface.canvas, theme.colors.surface.panel)
                        < contrast_ratio(raw.surface.canvas, raw.surface.panel)
                );
                assert!(
                    contrast_ratio(theme.colors.surface.raised, theme.colors.surface.panel)
                        > contrast_ratio(raw.surface.raised, raw.surface.panel)
                );
                assert!(
                    contrast_ratio(theme.colors.surface.sunken, theme.colors.surface.panel)
                        < contrast_ratio(raw.surface.sunken, raw.surface.panel)
                );
            }
        }
    }

    #[test]
    fn resolved_themes_pass_contrast_rules() {
        for palette in builtin_palettes() {
            for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, None);
                assert_eq!(
                    contrast_failures(&theme.colors, mode),
                    Vec::new(),
                    "{} {mode}",
                    palette.id.0
                );
            }
        }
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
    fn floating_shadows_have_one_dark_highlight_in_each_style() {
        let palette = palette_by_id("graphite");
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let dark = AppTheme::resolve(style, &palette, ResolvedMode::Dark, None);
            let light = AppTheme::resolve(style, &palette, ResolvedMode::Light, None);
            for elevation in [Elevation::Popover, Elevation::Overlay] {
                let floating = dark.floating_shadow(elevation);
                let expected_highlight =
                    BoxShadow::new(px(0.), px(1.), dark.colors.effect.highlight).inset();
                assert_eq!(floating.len(), 2);
                assert_eq!(floating.last(), Some(&expected_highlight));
                assert_eq!(light.floating_shadow(elevation), light.shadow(elevation));
            }
        }
    }

    #[test]
    fn category_colors_are_stable_and_distinct() {
        for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
            let reference = AppTheme::resolve(
                StyleTheme::Precision,
                &palette_by_id("graphite"),
                mode,
                None,
            );
            for palette in builtin_palettes() {
                let theme = AppTheme::resolve(StyleTheme::Tactile, &palette, mode, None);
                assert_eq!(theme.category(Category::Text), theme.colors.text.secondary);
                for (index, category) in CATEGORIES.into_iter().enumerate() {
                    let color = theme.category(category);
                    if category != Category::Text {
                        assert_eq!(color, reference.category(category));
                    }
                    assert!(
                        CATEGORIES[..index]
                            .iter()
                            .all(|previous| color != theme.category(*previous))
                    );
                }
            }
        }
    }

    #[test]
    fn cover_gradient_depends_on_seed_and_appearance() {
        let graphite = palette_by_id("graphite");
        let tide = palette_by_id("tide");
        let light = AppTheme::resolve(StyleTheme::Precision, &graphite, ResolvedMode::Light, None);
        let other = AppTheme::resolve(StyleTheme::Tactile, &tide, ResolvedMode::Light, None);
        let dark = AppTheme::resolve(StyleTheme::Precision, &graphite, ResolvedMode::Dark, None);
        let cover = light.cover_gradient(u64::MAX);
        assert_eq!(cover, other.cover_gradient(u64::MAX));
        assert_ne!(cover, light.cover_gradient(u64::MAX - 1));
        assert_ne!(cover, dark.cover_gradient(u64::MAX));
        assert_eq!(
            light.cover_gradient(360 * 16 + 350),
            gradient(
                135.,
                hsla(350. / 360., 0.45, 0.82, 1.),
                hsla(34. / 360., 0.45, 0.72, 1.),
            )
        );
    }

    #[test]
    fn state_layers_composite_over_translucent_base() {
        let mut theme = AppTheme::resolve(
            StyleTheme::Precision,
            &palette_by_id("tide"),
            ResolvedMode::Dark,
            None,
        );
        theme.colors.state.selected = hsla(0.5, 1., 0.5, 0.25);
        theme.colors.state.hover = hsla(0.25, 1., 0.5, 0.5);
        let base = hsla(0.75, 1., 0.5, 0.75);
        let state = &theme.colors.state;
        let selected = composite_over(base, state.selected);
        for (interaction, expected) in [
            (Interaction::Rest, base),
            (Interaction::Hover, composite_over(base, state.hover)),
            (Interaction::Pressed, composite_over(base, state.pressed)),
            (Interaction::Selected, selected),
            (
                Interaction::SelectedHover,
                composite_over(selected, state.hover),
            ),
        ] {
            assert_eq!(theme.state_layer(base, interaction), expected);
        }
    }

    #[test]
    fn surface_tint_keeps_the_tone_and_applies_the_mode_alpha() {
        let palette = palette_by_id("graphite");
        let tone = hsla(0.02, 0.64, 0.47, 1.);
        for (mode, alpha) in [(ResolvedMode::Light, 0.10), (ResolvedMode::Dark, 0.16)] {
            let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, None);
            let tint = theme.surface_tint(tone);
            assert_eq!((tint.h, tint.s, tint.l), (tone.h, tone.s, tone.l));
            assert_eq!(tint.a, alpha);
            assert_eq!(
                theme.danger_surface(),
                theme.surface_tint(theme.colors.status.danger)
            );
        }
    }

    #[test]
    fn media_backdrops_are_neutral_for_every_palette() {
        for palette in builtin_palettes() {
            for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, None);
                for (backdrop, lightness) in [
                    (MediaBackdrop::Dark, 0.08),
                    (MediaBackdrop::Light, 0.96),
                    (MediaBackdrop::Gray, 0.46),
                ] {
                    assert_eq!(
                        theme.media_backdrop(backdrop),
                        hsla(0., 0., lightness, 1.).into()
                    );
                }
                let (square, base) = match mode {
                    ResolvedMode::Light => (0.86, 0.96),
                    ResolvedMode::Dark => (0.26, 0.20),
                };
                let square = hsla(0., 0., square, 1.);
                assert_eq!(
                    theme.media_backdrop(MediaBackdrop::Checker),
                    checkerboard(square, 12.)
                );
                assert_eq!(theme.media_checker(8.), checkerboard(square, 8.));
                assert_eq!(theme.media_checker_base(), hsla(0., 0., base, 1.).into());
            }
        }
    }

    #[test]
    fn accent_gradient_uses_the_resolved_accent() {
        let override_accent = Rgba {
            r: 0.2,
            g: 0.4,
            b: 0.6,
            a: 1.,
        };
        for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
            let theme = AppTheme::resolve(
                StyleTheme::Precision,
                &palette_by_id("graphite"),
                mode,
                Some(override_accent),
            );
            let start = theme.colors.accent.default;
            assert_eq!(start, override_accent.into());
            let accent: Rgba = start.into();
            let language: Rgba = theme.category(Category::Language).into();
            let midpoint = Rgba {
                r: (accent.r + language.r) / 2.,
                g: (accent.g + language.g) / 2.,
                b: (accent.b + language.b) / 2.,
                a: 1.,
            };
            assert_eq!(
                theme.accent_gradient(),
                gradient(135., start, midpoint.into())
            );
        }
    }

    #[test]
    fn derived_theme_tokens_match_spec() {
        let palette = palette_by_id("graphite");
        let mut sections = Vec::new();
        for (style, mode) in [
            (StyleTheme::Precision, ResolvedMode::Light),
            (StyleTheme::Tactile, ResolvedMode::Dark),
        ] {
            let theme = AppTheme::resolve(style, &palette, mode, None);
            let colors = [
                ("border_strong", theme.border_strong()),
                ("border_hairline", theme.border_hairline()),
                ("accent_glow", theme.accent_glow()),
                ("scrim_soft", theme.scrim_soft()),
                ("danger_surface", theme.danger_surface()),
            ]
            .map(|(name, color)| format!("{name}: {}", hex_string(color)));
            let categories = CATEGORIES
                .map(|category| format!("{category:?}: {}", hex_string(theme.category(category))));
            let backgrounds = [
                ("cover", theme.cover_gradient(2026)),
                ("accent", theme.accent_gradient()),
                ("checker", theme.media_checker(8.)),
                ("checker_base", theme.media_checker_base()),
            ]
            .map(|(name, background)| format!("{name}: {background:?}"));
            sections.push(format!(
                "{style:?} {mode}\n{}\n{}\n{}\nhero: {:?}\nfloating: {:?}\noutset: {:?}\ninset: {:?}",
                colors.join("\n"),
                categories.join("\n"),
                backgrounds.join("\n"),
                theme.hero_wash(),
                theme.floating_shadow(Elevation::Overlay),
                theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.raised),
                theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.raised),
            ));
        }
        insta::assert_snapshot!(sections.join("\n\n"));
    }

    #[test]
    fn curated_studio_tokens_adapt_to_light_and_dark() {
        let palette = palette_by_id("graphite");
        let light = AppTheme::resolve(StyleTheme::Precision, &palette, ResolvedMode::Light, None);
        let dark = AppTheme::resolve(StyleTheme::Precision, &palette, ResolvedMode::Dark, None);
        assert_ne!(
            light.curated_cover_gradient(0),
            dark.curated_cover_gradient(0)
        );
        assert_ne!(
            light.curated_cover_gradient(0),
            light.curated_cover_gradient(1)
        );
        assert_ne!(light.curated_cover_accent(0), dark.curated_cover_accent(0));
        assert_ne!(light.hero_atmosphere(), dark.hero_atmosphere());
        assert_ne!(light.cover_scrim(), dark.cover_scrim());
        assert_ne!(light.cover_top_scrim(), light.cover_scrim());
        assert_eq!(
            light
                .composer_focus_shadow(light.colors.surface.panel)
                .len(),
            2
        );
        assert_eq!(
            dark.composer_focus_shadow(dark.colors.surface.panel).len(),
            2
        );
    }

    #[test]
    fn canvas_fade_starts_at_the_canvas_surface_and_follows_the_angle() {
        for palette in builtin_palettes() {
            for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, None);
                let base = theme.colors.surface.canvas;
                assert_eq!(
                    theme.canvas_fade(180.),
                    gradient(180., base, base.alpha(0.))
                );
                assert_ne!(theme.canvas_fade(0.), theme.canvas_fade(180.));
                assert_ne!(theme.canvas_fade(90.), theme.canvas_fade(270.));
            }
        }
    }

    #[test]
    fn home_background_mixes_the_palette_surfaces_in_both_modes() {
        for palette in builtin_palettes() {
            for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                let theme = AppTheme::resolve(StyleTheme::Precision, &palette, mode, None);
                assert_ne!(theme.colors.surface.canvas, theme.colors.surface.panel);
                let expected: Hsla = match mode {
                    ResolvedMode::Light => mix_srgb(
                        theme.colors.surface.panel.into(),
                        theme.colors.surface.canvas.into(),
                        0.65,
                    )
                    .into(),
                    ResolvedMode::Dark => mix_srgb(
                        theme.colors.surface.raised.into(),
                        theme.colors.surface.canvas.into(),
                        0.20,
                    )
                    .into(),
                };
                assert_eq!(theme.home_background(), expected);
                assert_ne!(theme.home_background(), theme.colors.surface.canvas);
                let result: Rgba = theme.home_background().into();
                let canvas: Rgba = theme.colors.surface.canvas.into();
                let target: Rgba = match mode {
                    ResolvedMode::Light => theme.colors.surface.panel.into(),
                    ResolvedMode::Dark => theme.colors.surface.raised.into(),
                };
                let distance = |from: Rgba, to: Rgba| {
                    (from.r - to.r).abs() + (from.g - to.g).abs() + (from.b - to.b).abs()
                };
                let span = distance(canvas, target);
                assert!(span > 0.);
                assert!(distance(result, canvas) > 0.);
                assert!(distance(result, target) > 0.);
                assert!(distance(result, canvas) < span);
                assert!(distance(result, target) < span);
            }
        }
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

    #[test]
    fn accent_override_meets_contrast_on_derived_surfaces() {
        let override_colors = [
            parse_hex_color("#ffff00").unwrap(),
            parse_hex_color("#3b82f6").unwrap(),
            parse_hex_color("#101010").unwrap(),
            parse_hex_color("#f43f5e").unwrap(),
        ];
        for palette_id in ["graphite", "paper", "tide"] {
            let palette = palette_by_id(palette_id);
            for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
                for accent in override_colors {
                    let theme =
                        AppTheme::resolve(StyleTheme::Precision, &palette, mode, Some(accent));
                    assert!(
                        contrast_ratio(theme.colors.accent.text, theme.colors.surface.panel) >= 4.5
                    );
                    assert!(
                        contrast_ratio(theme.colors.accent.text, theme.colors.surface.sunken)
                            >= 4.5
                    );
                }
            }
        }
    }
}
