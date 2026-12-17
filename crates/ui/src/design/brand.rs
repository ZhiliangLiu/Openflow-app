extern crate gpui_kit as gpui;
use gpui_kit::component::Size;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, ElementId, Hsla, ImageSource, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement, Path, PathBuilder, Pixels, RenderOnce, SharedString, Styled as _,
    StyledImage as _, Window, canvas, div, img, point, px, relative,
};
use theme::{AppTheme, ResolvedMode, TypographyRole};

use crate::assets::cover_art_path;
use crate::design::status::StatusBadge;
use crate::design::typography;

use super::generative_art::{ArtTone, GenerativeArt};

const FNV_OFFSET_BASIS: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;
const COVER_ASPECT: f32 = 4.0 / 3.0;
const SCRIM_HEIGHT_FRACTION: f32 = 0.44;
const TOP_SCRIM_HEIGHT_FRACTION: f32 = 0.32;
const MONOGRAM_OPACITY: f32 = 0.88;
const WATERMARK_STROKE_PX: f32 = 1.25;

fn cover_seed(project_id: &str) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for byte in project_id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

const COVER_FALLBACK_SEEDS: [u64; 4] = [19, 32, 5, 9];

fn cover_fallback_seed(seed: u64) -> u64 {
    COVER_FALLBACK_SEEDS[(seed % 4) as usize]
}

pub(crate) fn card_media_radius(theme: &AppTheme) -> Pixels {
    (theme.style.radius.card - theme.style.border.width).max(px(0.))
}

fn card_cover_radius(theme: &AppTheme) -> Pixels {
    card_media_radius(theme)
}

fn cover_art_fallback(seed: u64, radius: Pixels, base: Hsla) -> AnyElement {
    div()
        .relative()
        .size_full()
        .rounded_tl(radius)
        .rounded_tr(radius)
        .bg(base)
        .child(
            div()
                .absolute()
                .top(radius)
                .left(radius)
                .right(radius)
                .bottom_0()
                .child(GenerativeArt::new(seed).tone(ArtTone::Soft).size_full()),
        )
        .into_any_element()
}

fn cover_image(
    source: impl Into<ImageSource>,
    id: ElementId,
    fallback_seed: u64,
    radius: Pixels,
    base: Hsla,
) -> impl IntoElement {
    img(source)
        .object_fit(ObjectFit::Cover)
        .size_full()
        .rounded_tl(radius)
        .rounded_tr(radius)
        .with_loading(move || cover_art_fallback(fallback_seed, radius, base))
        .with_fallback(move || cover_art_fallback(fallback_seed, radius, base))
        .id(id)
}

#[derive(IntoElement)]
pub struct CoverArt {
    seed: u64,
    name: SharedString,
    image: Option<ImageSource>,
    status: Option<StatusBadge>,
}

impl CoverArt {
    pub fn new(project_id: &str, name: SharedString) -> Self {
        Self {
            seed: cover_seed(project_id),
            name,
            image: None,
            status: None,
        }
    }

    pub fn image(mut self, image: Option<ImageSource>) -> Self {
        self.image = image;
        self
    }

    pub fn status(mut self, status: Option<StatusBadge>) -> Self {
        self.status = status;
        self
    }
}

impl RenderOnce for CoverArt {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (radius, gap, text_primary, mode, scrim, top_scrim, fallback_base) = {
            let theme = cx.global::<AppTheme>();
            (
                card_cover_radius(theme),
                theme.style.size_metrics(Size::Medium).gap,
                theme.colors.text.primary,
                theme.mode,
                theme.cover_scrim(),
                theme.cover_top_scrim(),
                theme.colors.surface.sunken,
            )
        };
        let has_image = self.image.is_some();
        let monogram = self
            .name
            .chars()
            .find(|character| !character.is_whitespace())
            .filter(|_| !has_image)
            .map(|character| SharedString::from(character.to_string()));
        let seed = self.seed;
        let curated_cover = cover_art_path(seed, mode);
        let cover_image_id = ElementId::Name(SharedString::from(format!("cover-art-{seed}")));
        let image = self.image;
        let status = self.status;

        div()
            .relative()
            .w_full()
            .h_full()
            .overflow_hidden()
            .rounded_tl(radius)
            .rounded_tr(radius)
            .map(|cover| {
                let mut cover = cover;
                cover.style().aspect_ratio = Some(COVER_ASPECT);
                cover
            })
            .when(!has_image, |cover| {
                let fallback_seed = cover_fallback_seed(seed);
                cover.child(cover_image(
                    curated_cover,
                    cover_image_id.clone(),
                    fallback_seed,
                    radius,
                    fallback_base,
                ))
            })
            .when_some(image, |cover, image| {
                let fallback_seed = cover_fallback_seed(seed);
                cover.child(cover_image(
                    image,
                    cover_image_id,
                    fallback_seed,
                    radius,
                    fallback_base,
                ))
            })
            .when(monogram.is_some(), |cover| {
                cover.child(
                    div()
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .w_full()
                        .h(relative(SCRIM_HEIGHT_FRACTION))
                        .bg(scrim),
                )
            })
            .when_some(monogram, |cover, monogram| {
                cover.child(
                    div().absolute().left(gap).bottom(gap).child(
                        typography(div(), TypographyRole::PageTitle, Size::Medium, cx)
                            .text_color(text_primary.opacity(MONOGRAM_OPACITY))
                            .child(monogram),
                    ),
                )
            })
            .when_some(status, |cover, status| {
                cover
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w_full()
                            .h(relative(TOP_SCRIM_HEIGHT_FRACTION))
                            .rounded_tl(radius)
                            .rounded_tr(radius)
                            .bg(top_scrim),
                    )
                    .child(div().absolute().top(gap).right(gap).child(status))
            })
    }
}

#[derive(Default, IntoElement)]
pub struct BrandBackdrop {
    children: Vec<AnyElement>,
}

impl BrandBackdrop {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ParentElement for BrandBackdrop {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for BrandBackdrop {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (atmosphere, line_color, accent_color, mode) = {
            let theme = cx.global::<AppTheme>();
            (
                theme.hero_atmosphere(),
                theme.colors.text.primary,
                theme.colors.accent.default,
                theme.mode,
            )
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .h_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(atmosphere[0]),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(atmosphere[1]),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(atmosphere[2]),
            )
            .child(
                canvas(
                    move |bounds, _window, _cx| watermark_paths(bounds, mode),
                    move |_bounds, paths, window, _cx| {
                        if let Some(path) = paths.arch {
                            window.paint_path(path, line_color.opacity(paths.line_alpha));
                        }
                        if let Some(path) = paths.flow {
                            window.paint_path(path, accent_color.opacity(paths.accent_alpha));
                        }
                        if let Some(path) = paths.orb {
                            window.paint_path(path, accent_color.opacity(paths.accent_alpha * 1.4));
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .children(self.children)
    }
}

fn watermark_opacity(mode: ResolvedMode) -> (f32, f32) {
    match mode {
        ResolvedMode::Light => (0.075, 0.16),
        ResolvedMode::Dark => (0.095, 0.22),
    }
}

struct WatermarkPaths {
    arch: Option<Path>,
    flow: Option<Path>,
    orb: Option<Path>,
    line_alpha: f32,
    accent_alpha: f32,
}

fn watermark_paths(bounds: Bounds<Pixels>, mode: ResolvedMode) -> WatermarkPaths {
    let (line_alpha, accent_alpha) = watermark_opacity(mode);
    if bounds.size.width <= Pixels::ZERO || bounds.size.height <= Pixels::ZERO {
        return WatermarkPaths {
            arch: None,
            flow: None,
            orb: None,
            line_alpha,
            accent_alpha,
        };
    }
    let width: f32 = bounds.size.width.into();
    let height: f32 = bounds.size.height.into();

    let arch_height = (height * 0.82).min(width * 0.56).max(64.0);
    let arch_width = arch_height * 0.72;
    let radius = arch_width * 0.5;
    let right_margin = (width * 0.08).max(16.0);
    let center_x = f32::from(bounds.origin.x) + width - right_margin - radius;
    let bottom_y = f32::from(bounds.origin.y) + height + arch_height * 0.12;
    let spring_y = bottom_y - (arch_height - radius);
    let left_x = center_x - radius;
    let right_x = center_x + radius;

    let mut arch_builder = PathBuilder::stroke(px(WATERMARK_STROKE_PX));
    arch_builder.move_to(point(px(left_x), px(bottom_y)));
    arch_builder.line_to(point(px(left_x), px(spring_y)));
    arch_builder.arc_to(
        point(px(radius), px(radius)),
        px(0.),
        false,
        true,
        point(px(right_x), px(spring_y)),
    );
    arch_builder.line_to(point(px(right_x), px(bottom_y)));

    let flow_start_x = left_x + arch_width * 0.36;
    let focal_x = left_x + arch_width * 0.65;
    let focal_y = spring_y;
    let mut flow_builder = PathBuilder::stroke(px(WATERMARK_STROKE_PX));
    flow_builder.move_to(point(px(flow_start_x), px(bottom_y)));
    flow_builder.cubic_bezier_to(
        point(px(focal_x), px(focal_y)),
        point(px(flow_start_x), px(spring_y + radius * 0.55)),
        point(px(focal_x - radius * 0.18), px(focal_y + radius * 0.28)),
    );

    let orb_radius = (arch_width * 0.045).clamp(3.0, 7.0);
    let mut orb_builder = PathBuilder::fill();
    orb_builder.move_to(point(px(focal_x - orb_radius), px(focal_y)));
    orb_builder.arc_to(
        point(px(orb_radius), px(orb_radius)),
        px(0.),
        false,
        true,
        point(px(focal_x + orb_radius), px(focal_y)),
    );
    orb_builder.arc_to(
        point(px(orb_radius), px(orb_radius)),
        px(0.),
        false,
        true,
        point(px(focal_x - orb_radius), px(focal_y)),
    );
    orb_builder.close();

    WatermarkPaths {
        arch: arch_builder.build().ok(),
        flow: flow_builder.build().ok(),
        orb: orb_builder.build().ok(),
        line_alpha,
        accent_alpha,
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::{
        Bounds, CoverArt, SharedString, StatusBadge, cover_fallback_seed, cover_seed, point, px,
        watermark_opacity, watermark_paths,
    };
    use crate::design::status::StatusTone;
    use gpui::test::TestWindowExt as _;
    use gpui::{
        App, Background, Context, ImageCacheError, ImageSource, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, Window, div,
    };
    use gpui_kit::Size as Dimensions;
    use std::collections::HashSet;
    use std::sync::Arc;
    use theme::{AppTheme, PaletteId, ResolvedMode, StyleTheme, ThemeRegistry};

    fn resolve_theme(style: StyleTheme) -> AppTheme {
        let registry = ThemeRegistry::with_builtins();
        let palette = registry
            .palette(&PaletteId::default())
            .expect("default palette");
        AppTheme::resolve(style, palette, ResolvedMode::Light, None)
    }

    struct CoverHost;

    impl Render for CoverHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(240.)).h(px(180.)).child(
                CoverArt::new("cover-regression", SharedString::from("Night Courier"))
                    .image(Some(ImageSource::Custom(Arc::new(
                        |_: &mut Window, _: &mut App| {
                            Some(Err(ImageCacheError::Asset("cover-regression".into())))
                        },
                    ))))
                    .status(Some(StatusBadge::new(StatusTone::Info, "Current"))),
            )
        }
    }

    #[gpui_kit::test]
    fn cover_art_rounds_fallback_and_status_scrim_to_the_card_inner_radius(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui::init);
        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            let theme = cx.update(|cx| {
                let theme = resolve_theme(style);
                theme::install(theme.clone(), cx);
                theme
            });
            let (_, window) = cx.add_window_view(|_, _| CoverHost);
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window.run_until_parked();
            window.update(|window, cx| window.render_frame(cx));

            let scale = window.update(|window, _| window.scale_factor());
            let quads = window.update(|window, _| crate::design::painted_quads(window));
            let radius = (theme.style.radius.card - theme.style.border.width)
                .max(px(0.))
                .scale(scale);
            let square = px(0.).scale(scale);
            let base: Background = theme.colors.surface.sunken.into();
            let fallback = quads.iter().find(|quad| {
                quad.background == base
                    && quad.corner_radii.top_left == radius
                    && quad.corner_radii.top_right == radius
                    && quad.corner_radii.bottom_left == square
                    && quad.corner_radii.bottom_right == square
            });
            assert!(
                fallback.is_some(),
                "{style:?}: the loading and error fallback keeps the cover corner radius"
            );
            let scrim = quads.iter().find(|quad| {
                quad.background == theme.cover_top_scrim()
                    && quad.corner_radii.top_left == radius
                    && quad.corner_radii.top_right == radius
                    && quad.corner_radii.bottom_left == square
                    && quad.corner_radii.bottom_right == square
            });
            assert!(
                scrim.is_some(),
                "{style:?}: the status scrim keeps the cover corner radius"
            );
        }
    }

    #[test]
    fn cover_fallback_seed_matches_curated_cover_slots() {
        use crate::design::generative_art::palette_slot;

        for (seed, palette) in [(0, 0), (1, 1), (2, 2), (3, 4), (4, 0), (7, 4)] {
            assert_eq!(
                palette_slot(cover_fallback_seed(seed)),
                palette,
                "cover slot {seed}"
            );
        }
    }

    #[test]
    fn same_project_identifier_keeps_cover_seed() {
        assert_eq!(cover_seed("project-alpha"), cover_seed("project-alpha"));
        assert_ne!(cover_seed("project-alpha"), cover_seed("project-beta"));
    }

    #[test]
    fn cover_seed_distributes_adjacent_project_ids() {
        let seeds: HashSet<u64> = (0..12)
            .map(|index| cover_seed(&format!("project-{index}")))
            .collect();
        assert!(seeds.len() >= 11, "only {} distinct seeds", seeds.len());
    }

    #[test]
    fn watermark_paths_build_once_for_valid_bounds() {
        let bounds = Bounds::new(point(px(0.), px(0.)), Dimensions::new(px(400.), px(300.)));
        let paths = watermark_paths(bounds, ResolvedMode::Light);
        assert!(paths.arch.is_some());
        assert!(paths.flow.is_some());
        assert!(paths.orb.is_some());

        let empty = watermark_paths(
            Bounds::new(point(px(0.), px(0.)), Dimensions::new(px(0.), px(0.))),
            ResolvedMode::Dark,
        );
        assert!(empty.arch.is_none());
        assert!(empty.flow.is_none());
        assert!(empty.orb.is_none());
    }

    #[test]
    fn watermark_opacity_adapts_for_light_and_dark() {
        let (light_line, light_accent) = watermark_opacity(ResolvedMode::Light);
        let (dark_line, dark_accent) = watermark_opacity(ResolvedMode::Dark);
        assert!((0.0..0.15).contains(&light_line));
        assert!(dark_line > light_line);
        assert!(dark_accent > light_accent);
    }
}
