extern crate gpui_kit as gpui;
use std::cell::RefCell;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, Background, Bounds, IntoElement, ParentElement as _, Path, PathBuilder, Pixels, Point,
    RenderOnce, StyleRefinement, Styled, Window, canvas, div, point, px,
};
use theme::{AppTheme, Category};

const SPLITMIX_INCREMENT: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX_MULTIPLIER_A: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX_MULTIPLIER_B: u64 = 0x94d0_49bb_1331_11eb;
const CACHE_CAPACITY: usize = 64;
const CATEGORIES: [Category; 5] = [
    Category::Language,
    Category::Image,
    Category::Video,
    Category::Audio,
    Category::Tool,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArtTone {
    Vivid,
    #[default]
    Soft,
    Muted,
}

#[derive(Clone, Debug, IntoElement, PartialEq)]
pub struct GenerativeArt {
    seed: u64,
    tone: ArtTone,
    style: StyleRefinement,
}

impl GenerativeArt {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            tone: ArtTone::Soft,
            style: StyleRefinement::default(),
        }
    }

    pub fn tone(mut self, tone: ArtTone) -> Self {
        self.tone = tone;
        self
    }
}

impl Styled for GenerativeArt {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for GenerativeArt {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let seed = self.seed;
        let tone = self.tone;
        let style = self.style;
        let theme = cx.global::<AppTheme>();
        let has_width = style.size.width.is_some()
            || style.min_size.width.is_some()
            || style.max_size.width.is_some();
        let has_height = style.size.height.is_some()
            || style.min_size.height.is_some()
            || style.max_size.height.is_some();
        div()
            .bg(theme.colors.surface.sunken)
            .when(!has_width, |element| element.w_full())
            .when(!has_height && style.aspect_ratio.is_none(), |element| {
                element.h_full()
            })
            .when_some(style.size.width, |element, width| element.w(width))
            .when_some(style.size.height, |element, height| element.h(height))
            .when_some(style.min_size.width, |element, width| element.min_w(width))
            .when_some(style.min_size.height, |element, height| {
                element.min_h(height)
            })
            .when_some(style.max_size.width, |element, width| element.max_w(width))
            .when_some(style.max_size.height, |element, height| {
                element.max_h(height)
            })
            .map(|element| {
                let mut element = element;
                element.style().aspect_ratio = style.aspect_ratio;
                element
            })
            .child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _, window, cx| {
                        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                            return;
                        }
                        let geometry = geometry_for(seed, bounds);
                        let theme = cx.global::<AppTheme>();
                        for shape in &geometry.shapes {
                            window.paint_path(
                                shape.path.clone(),
                                paint_fill(shape.role, tone, &geometry, theme),
                            );
                        }
                    },
                )
                .size_full(),
            )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct NormalizedPoint {
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Disk {
    center: NormalizedPoint,
    radius_x: f32,
    radius_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Ribbon {
    start: NormalizedPoint,
    end: NormalizedPoint,
    upper_a: NormalizedPoint,
    upper_b: NormalizedPoint,
    return_start: NormalizedPoint,
    return_end: NormalizedPoint,
    lower_a: NormalizedPoint,
    lower_b: NormalizedPoint,
}

#[derive(Clone, Debug, PartialEq)]
struct Patch {
    dots: Vec<Disk>,
}

#[derive(Clone, Debug, PartialEq)]
enum Primitive {
    Disk(Disk),
    Ribbon(Ribbon),
    Patch(Patch),
}

#[derive(Clone, Debug, PartialEq)]
struct Composition {
    hue_seed: u64,
    category: usize,
    primitives: Vec<Primitive>,
}

impl Composition {
    fn new(seed: u64) -> Self {
        let mut state = seed;
        let hue_seed = splitmix_next(&mut state);
        let mirror = splitmix_next(&mut state) & 1 == 1;
        let category = (splitmix_next(&mut state) % CATEGORIES.len() as u64) as usize;
        let ribbon_offset = signed_fraction(splitmix_next(&mut state)) * 0.025;
        let second_ribbon = splitmix_next(&mut state) & 1 == 1;
        let patch_x = 0.31 + signed_fraction(splitmix_next(&mut state)) * 0.012;
        let patch_y = 0.34 + signed_fraction(splitmix_next(&mut state)) * 0.012;
        let disk_x = 0.61 + unit_fraction(splitmix_next(&mut state)) * 0.02;
        let disk_y = 0.47 + unit_fraction(splitmix_next(&mut state)) * 0.02;

        let mut primitives = vec![Primitive::Ribbon(ribbon(ribbon_offset))];
        if second_ribbon {
            primitives.push(Primitive::Ribbon(scale_ribbon(ribbon(-ribbon_offset))));
        }
        primitives.push(Primitive::Disk(Disk {
            center: NormalizedPoint {
                x: disk_x,
                y: disk_y,
            },
            radius_x: 0.34,
            radius_y: 0.44,
        }));
        primitives.push(Primitive::Patch(patch(patch_x, patch_y)));

        if mirror {
            for primitive in &mut primitives {
                mirror_primitive(primitive);
            }
        }

        Self {
            hue_seed,
            category,
            primitives,
        }
    }
}

fn splitmix_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(SPLITMIX_INCREMENT);
    let mut value = *state;
    value = (value ^ (value >> 30)).wrapping_mul(SPLITMIX_MULTIPLIER_A);
    value = (value ^ (value >> 27)).wrapping_mul(SPLITMIX_MULTIPLIER_B);
    value ^ (value >> 31)
}

fn unit_fraction(word: u64) -> f32 {
    ((word >> 40) as f32) / 16_777_216.0
}

fn signed_fraction(word: u64) -> f32 {
    unit_fraction(word) * 2.0 - 1.0
}

fn ribbon(jitter: f32) -> Ribbon {
    Ribbon {
        start: NormalizedPoint {
            x: 0.05,
            y: 0.63 + jitter,
        },
        end: NormalizedPoint {
            x: 0.85,
            y: 0.47 + jitter,
        },
        upper_a: NormalizedPoint {
            x: 0.18,
            y: 0.19 + jitter,
        },
        upper_b: NormalizedPoint {
            x: 0.55,
            y: 0.68 + jitter,
        },
        return_start: NormalizedPoint {
            x: 0.90,
            y: 0.72 + jitter,
        },
        return_end: NormalizedPoint {
            x: 0.11,
            y: 0.88 + jitter,
        },
        lower_a: NormalizedPoint {
            x: 0.64,
            y: 0.93 + jitter,
        },
        lower_b: NormalizedPoint {
            x: 0.38,
            y: 0.64 + jitter,
        },
    }
}

fn scale_ribbon(ribbon: Ribbon) -> Ribbon {
    let scale = |point: NormalizedPoint| NormalizedPoint {
        x: point.x * 0.58 + 0.32,
        y: point.y * 0.55 + 0.06,
    };
    Ribbon {
        start: scale(ribbon.start),
        end: scale(ribbon.end),
        upper_a: scale(ribbon.upper_a),
        upper_b: scale(ribbon.upper_b),
        return_start: scale(ribbon.return_start),
        return_end: scale(ribbon.return_end),
        lower_a: scale(ribbon.lower_a),
        lower_b: scale(ribbon.lower_b),
    }
}

fn patch(origin_x: f32, origin_y: f32) -> Patch {
    let mut dots = Vec::with_capacity(6);
    for row in 0..2 {
        for column in 0..3 {
            dots.push(Disk {
                center: NormalizedPoint {
                    x: origin_x + column as f32 * 0.065,
                    y: origin_y + row as f32 * 0.07,
                },
                radius_x: 0.02,
                radius_y: 0.025,
            });
        }
    }
    Patch { dots }
}

fn mirror_point(point: &mut NormalizedPoint) {
    point.x = 1.0 - point.x;
}

fn mirror_primitive(primitive: &mut Primitive) {
    match primitive {
        Primitive::Disk(disk) => mirror_point(&mut disk.center),
        Primitive::Ribbon(ribbon) => {
            mirror_point(&mut ribbon.start);
            mirror_point(&mut ribbon.end);
            mirror_point(&mut ribbon.upper_a);
            mirror_point(&mut ribbon.upper_b);
            mirror_point(&mut ribbon.return_start);
            mirror_point(&mut ribbon.return_end);
            mirror_point(&mut ribbon.lower_a);
            mirror_point(&mut ribbon.lower_b);
        }
        Primitive::Patch(patch) => {
            for dot in &mut patch.dots {
                mirror_point(&mut dot.center);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaintRole {
    Disk,
    Ribbon,
    AccentRibbon,
    Patch,
}

#[derive(Clone, Debug)]
struct PaintedShape {
    role: PaintRole,
    path: Path,
}

#[derive(Clone, Debug)]
struct ArtGeometry {
    hue_seed: u64,
    category: usize,
    shapes: Vec<PaintedShape>,
}

#[derive(Clone, Debug)]
struct CachedGeometry {
    seed: u64,
    bounds: Bounds<Pixels>,
    geometry: ArtGeometry,
}

thread_local! {
    static GEOMETRY_CACHE: RefCell<Vec<CachedGeometry>> = const { RefCell::new(Vec::new()) };
}

fn geometry_for(seed: u64, bounds: Bounds<Pixels>) -> ArtGeometry {
    GEOMETRY_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache
            .iter()
            .find(|entry| entry.seed == seed && entry.bounds == bounds)
        {
            return entry.geometry.clone();
        }
        let composition = Composition::new(seed);
        let geometry = ArtGeometry {
            hue_seed: composition.hue_seed,
            category: composition.category,
            shapes: build_shapes(&composition, bounds),
        };
        if cache.len() >= CACHE_CAPACITY {
            cache.remove(0);
        }
        cache.push(CachedGeometry {
            seed,
            bounds,
            geometry: geometry.clone(),
        });
        geometry
    })
}

fn build_shapes(composition: &Composition, bounds: Bounds<Pixels>) -> Vec<PaintedShape> {
    let mut shapes = Vec::with_capacity(composition.primitives.len());
    let mut ribbon_index = 0;
    for primitive in &composition.primitives {
        let (role, path) = match primitive {
            Primitive::Disk(disk) => (PaintRole::Disk, build_disk(disk, bounds)),
            Primitive::Ribbon(ribbon) => {
                let role = if ribbon_index == 0 {
                    PaintRole::Ribbon
                } else {
                    PaintRole::AccentRibbon
                };
                ribbon_index += 1;
                (role, build_ribbon(ribbon, bounds))
            }
            Primitive::Patch(patch) => (PaintRole::Patch, build_patch(patch, bounds)),
        };
        if let Some(path) = path {
            shapes.push(PaintedShape { role, path });
        }
    }
    shapes
}

fn map_point(bounds: Bounds<Pixels>, normalized: NormalizedPoint) -> Point<Pixels> {
    point(
        bounds.origin.x + bounds.size.width * normalized.x,
        bounds.origin.y + bounds.size.height * normalized.y,
    )
}

fn pixel_radius(bounds: Bounds<Pixels>, disk: &Disk) -> Pixels {
    (bounds.size.width * disk.radius_x).min(bounds.size.height * disk.radius_y)
}

fn build_disk(disk: &Disk, bounds: Bounds<Pixels>) -> Option<Path> {
    let center = map_point(bounds, disk.center);
    let radius = pixel_radius(bounds, disk);
    if radius <= px(0.) {
        return None;
    }
    let mut builder = PathBuilder::fill();
    builder.move_to(point(center.x - radius, center.y));
    builder.arc_to(
        point(radius, radius),
        px(0.),
        false,
        true,
        point(center.x + radius, center.y),
    );
    builder.arc_to(
        point(radius, radius),
        px(0.),
        false,
        true,
        point(center.x - radius, center.y),
    );
    builder.close();
    builder.build().ok()
}

fn build_ribbon(ribbon: &Ribbon, bounds: Bounds<Pixels>) -> Option<Path> {
    let mut builder = PathBuilder::fill();
    builder.move_to(map_point(bounds, ribbon.start));
    builder.cubic_bezier_to(
        map_point(bounds, ribbon.end),
        map_point(bounds, ribbon.upper_a),
        map_point(bounds, ribbon.upper_b),
    );
    builder.line_to(map_point(bounds, ribbon.return_start));
    builder.cubic_bezier_to(
        map_point(bounds, ribbon.return_end),
        map_point(bounds, ribbon.lower_a),
        map_point(bounds, ribbon.lower_b),
    );
    builder.close();
    builder.build().ok()
}

fn build_patch(patch: &Patch, bounds: Bounds<Pixels>) -> Option<Path> {
    let mut builder = PathBuilder::fill();
    let mut contour_count = 0;
    for dot in &patch.dots {
        let center = map_point(bounds, dot.center);
        let radius = pixel_radius(bounds, dot);
        if radius <= px(0.) {
            continue;
        }
        builder.move_to(point(center.x - radius, center.y));
        builder.arc_to(
            point(radius, radius),
            px(0.),
            false,
            true,
            point(center.x + radius, center.y),
        );
        builder.arc_to(
            point(radius, radius),
            px(0.),
            false,
            true,
            point(center.x - radius, center.y),
        );
        builder.close();
        contour_count += 1;
    }
    if contour_count == 0 {
        return None;
    }
    builder.build().ok()
}

fn paint_fill(
    role: PaintRole,
    tone: ArtTone,
    geometry: &ArtGeometry,
    theme: &AppTheme,
) -> Background {
    let category = CATEGORIES
        .get(geometry.category)
        .copied()
        .unwrap_or(Category::Text);
    let cover = theme.cover_gradient(geometry.hue_seed);
    let muted = theme.colors.text.muted;
    match tone {
        ArtTone::Vivid => match role {
            PaintRole::Disk => cover.opacity(0.90),
            PaintRole::Ribbon => theme.category(category).opacity(0.35).into(),
            PaintRole::AccentRibbon => cover.opacity(0.35),
            PaintRole::Patch => muted.opacity(0.55).into(),
        },
        ArtTone::Soft => match role {
            PaintRole::Disk => cover.opacity(0.68),
            PaintRole::Ribbon => theme.category(category).opacity(0.18).into(),
            PaintRole::AccentRibbon => cover.opacity(0.18),
            PaintRole::Patch => muted.opacity(0.36).into(),
        },
        ArtTone::Muted => match role {
            PaintRole::Disk => muted.opacity(0.22).into(),
            PaintRole::Ribbon => muted.opacity(0.12).into(),
            PaintRole::AccentRibbon => muted.opacity(0.16).into(),
            PaintRole::Patch => muted.opacity(0.32).into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Composition, Disk, Primitive, Ribbon};
    use std::collections::HashSet;
    use theme::{ThemePreference, ThemeRegistry};

    fn disk_points(disk: &Disk, points: &mut Vec<(f32, f32)>) {
        points.push((disk.center.x, disk.center.y));
        points.push((disk.center.x - disk.radius_x, disk.center.y));
        points.push((disk.center.x + disk.radius_x, disk.center.y));
        points.push((disk.center.x, disk.center.y - disk.radius_y));
        points.push((disk.center.x, disk.center.y + disk.radius_y));
    }

    fn ribbon_points(ribbon: &Ribbon, points: &mut Vec<(f32, f32)>) {
        for point in [
            ribbon.start,
            ribbon.end,
            ribbon.upper_a,
            ribbon.upper_b,
            ribbon.return_start,
            ribbon.return_end,
            ribbon.lower_a,
            ribbon.lower_b,
        ] {
            points.push((point.x, point.y));
        }
    }

    fn normalized_points(composition: &Composition) -> Vec<(f32, f32)> {
        let mut points = Vec::new();
        for primitive in &composition.primitives {
            match primitive {
                Primitive::Disk(disk) => disk_points(disk, &mut points),
                Primitive::Ribbon(ribbon) => ribbon_points(ribbon, &mut points),
                Primitive::Patch(patch) => {
                    for dot in &patch.dots {
                        disk_points(dot, &mut points);
                    }
                }
            }
        }
        points
    }

    #[test]
    fn composition_is_stable_per_seed() {
        assert_eq!(Composition::new(0), Composition::new(0));
        assert_eq!(Composition::new(42), Composition::new(42));
        assert_eq!(Composition::new(u64::MAX), Composition::new(u64::MAX));
        assert_ne!(Composition::new(1), Composition::new(2));
    }

    #[test]
    fn composition_uses_three_to_five_normalized_shapes() {
        for seed in [0, 1, 2, 3, 7, 42, u64::MAX] {
            let composition = Composition::new(seed);
            assert!(
                (3..=5).contains(&composition.primitives.len()),
                "seed {seed} produced {} groups",
                composition.primitives.len()
            );
            for (x, y) in normalized_points(&composition) {
                assert!((0.0..=1.0).contains(&x), "seed {seed} x {x}");
                assert!((0.0..=1.0).contains(&y), "seed {seed} y {y}");
            }
        }
    }

    #[test]
    fn twenty_seeds_yield_at_least_six_distinct_hue_pairs() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let mut resolved = Vec::new();
        for seed in 0..20 {
            let composition = Composition::new(seed);
            let pair = (
                composition.hue_seed % 360,
                28 + (composition.hue_seed / 360) % 17,
            );
            resolved.push((pair, theme.cover_gradient(composition.hue_seed)));
        }
        let distinct: HashSet<_> = resolved.iter().map(|(pair, _)| *pair).collect();
        assert!(
            distinct.len() >= 6,
            "only {} distinct hue pairs",
            distinct.len()
        );
        for (pair, background) in &resolved {
            for (other_pair, other_background) in &resolved {
                if pair == other_pair {
                    assert_eq!(background, other_background);
                }
            }
        }
    }
}
