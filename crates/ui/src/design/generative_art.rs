extern crate gpui_kit as gpui;
use std::cell::RefCell;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Background, Bounds, IntoElement, ParentElement as _, Path, PathBuilder,
    Pixels, Point, RenderOnce, StyleRefinement, Styled, Window, canvas, div, point, px,
};
use theme::AppTheme;

const SPLITMIX_INCREMENT: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX_MULTIPLIER_A: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX_MULTIPLIER_B: u64 = 0x94d0_49bb_1331_11eb;
const CACHE_CAPACITY: usize = 64;
const HAIRLINE_WIDTH_PX: f32 = 1.5;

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

pub(crate) fn art_fallback(seed: u64, tone: ArtTone, radius: Pixels) -> AnyElement {
    GenerativeArt::new(seed)
        .tone(tone)
        .size_full()
        .rounded(radius)
        .into_any_element()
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
                element.style().corner_radii = style.corner_radii;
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
struct Arch {
    left: f32,
    right: f32,
    spring_y: f32,
    bottom_y: f32,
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct CurveStroke {
    start: NormalizedPoint,
    end: NormalizedPoint,
    control_a: NormalizedPoint,
    control_b: NormalizedPoint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompositionMotif {
    ArchStage,
    SilkFlow,
    ApertureArc,
    LightPlanes,
}

#[derive(Clone, Debug, PartialEq)]
enum Primitive {
    Arch(Arch),
    Disk(Disk),
    Ribbon(Ribbon),
    Hairline(CurveStroke),
}

#[derive(Clone, Debug, PartialEq)]
struct Composition {
    hue_seed: u64,
    motif: CompositionMotif,
    primitives: Vec<Primitive>,
}

#[cfg(test)]
pub(crate) fn palette_slot(seed: u64) -> usize {
    (Composition::new(seed).hue_seed % 12) as usize
}

impl Composition {
    fn new(seed: u64) -> Self {
        let mut state = seed;
        let hue_seed = splitmix_next(&mut state);
        let mirror = splitmix_next(&mut state) & 1 == 1;
        let motif = match splitmix_next(&mut state) % 4 {
            0 => CompositionMotif::ArchStage,
            1 => CompositionMotif::SilkFlow,
            2 => CompositionMotif::ApertureArc,
            _ => CompositionMotif::LightPlanes,
        };
        let shift_x = signed_fraction(splitmix_next(&mut state)) * 0.03;
        let shift_y = signed_fraction(splitmix_next(&mut state)) * 0.03;

        let mut primitives = match motif {
            CompositionMotif::ArchStage => arch_stage_primitives(shift_x, shift_y),
            CompositionMotif::SilkFlow => silk_flow_primitives(shift_x, shift_y),
            CompositionMotif::ApertureArc => aperture_arc_primitives(shift_x, shift_y),
            CompositionMotif::LightPlanes => light_planes_primitives(shift_x, shift_y),
        };

        if mirror {
            for primitive in &mut primitives {
                mirror_primitive(primitive);
            }
        }

        Self {
            hue_seed,
            motif,
            primitives,
        }
    }
}

fn arch_stage_primitives(shift_x: f32, shift_y: f32) -> Vec<Primitive> {
    vec![
        Primitive::Arch(Arch {
            left: 0.44 + shift_x,
            right: 0.86 + shift_x,
            spring_y: 0.38 + shift_y,
            bottom_y: 0.92,
        }),
        Primitive::Ribbon(Ribbon {
            start: NormalizedPoint {
                x: 0.14,
                y: 0.84 + shift_y,
            },
            end: NormalizedPoint {
                x: 0.72 + shift_x,
                y: 0.34 + shift_y,
            },
            upper_a: NormalizedPoint {
                x: 0.34,
                y: 0.72 + shift_y,
            },
            upper_b: NormalizedPoint {
                x: 0.56 + shift_x,
                y: 0.50 + shift_y,
            },
            return_start: NormalizedPoint {
                x: 0.74 + shift_x,
                y: 0.42 + shift_y,
            },
            return_end: NormalizedPoint {
                x: 0.22,
                y: 0.90 + shift_y,
            },
            lower_a: NormalizedPoint {
                x: 0.58 + shift_x,
                y: 0.62 + shift_y,
            },
            lower_b: NormalizedPoint {
                x: 0.40,
                y: 0.82 + shift_y,
            },
        }),
        Primitive::Disk(Disk {
            center: NormalizedPoint {
                x: 0.72 + shift_x,
                y: 0.33 + shift_y,
            },
            radius_x: 0.06,
            radius_y: 0.08,
        }),
        Primitive::Hairline(CurveStroke {
            start: NormalizedPoint {
                x: 0.41 + shift_x,
                y: 0.92,
            },
            end: NormalizedPoint {
                x: 0.89 + shift_x,
                y: 0.38 + shift_y,
            },
            control_a: NormalizedPoint {
                x: 0.41 + shift_x,
                y: 0.14 + shift_y,
            },
            control_b: NormalizedPoint {
                x: 0.89 + shift_x,
                y: 0.14 + shift_y,
            },
        }),
    ]
}

fn silk_flow_primitives(shift_x: f32, shift_y: f32) -> Vec<Primitive> {
    vec![
        Primitive::Ribbon(Ribbon {
            start: NormalizedPoint {
                x: 0.06,
                y: 0.62 + shift_y,
            },
            end: NormalizedPoint {
                x: 0.92,
                y: 0.36 + shift_y,
            },
            upper_a: NormalizedPoint {
                x: 0.28 + shift_x,
                y: 0.22 + shift_y,
            },
            upper_b: NormalizedPoint {
                x: 0.62 + shift_x,
                y: 0.72 + shift_y,
            },
            return_start: NormalizedPoint {
                x: 0.94,
                y: 0.52 + shift_y,
            },
            return_end: NormalizedPoint {
                x: 0.08,
                y: 0.78 + shift_y,
            },
            lower_a: NormalizedPoint {
                x: 0.64 + shift_x,
                y: 0.86 + shift_y,
            },
            lower_b: NormalizedPoint {
                x: 0.32 + shift_x,
                y: 0.46 + shift_y,
            },
        }),
        Primitive::Ribbon(Ribbon {
            start: NormalizedPoint {
                x: 0.18,
                y: 0.72 + shift_y,
            },
            end: NormalizedPoint {
                x: 0.88,
                y: 0.26 + shift_y,
            },
            upper_a: NormalizedPoint {
                x: 0.42 + shift_x,
                y: 0.40 + shift_y,
            },
            upper_b: NormalizedPoint {
                x: 0.68 + shift_x,
                y: 0.54 + shift_y,
            },
            return_start: NormalizedPoint {
                x: 0.90,
                y: 0.36 + shift_y,
            },
            return_end: NormalizedPoint {
                x: 0.24,
                y: 0.82 + shift_y,
            },
            lower_a: NormalizedPoint {
                x: 0.70 + shift_x,
                y: 0.66 + shift_y,
            },
            lower_b: NormalizedPoint {
                x: 0.44 + shift_x,
                y: 0.56 + shift_y,
            },
        }),
        Primitive::Disk(Disk {
            center: NormalizedPoint {
                x: 0.64 + shift_x,
                y: 0.40 + shift_y,
            },
            radius_x: 0.13,
            radius_y: 0.17,
        }),
        Primitive::Hairline(CurveStroke {
            start: NormalizedPoint {
                x: 0.08,
                y: 0.58 + shift_y,
            },
            end: NormalizedPoint {
                x: 0.92,
                y: 0.30 + shift_y,
            },
            control_a: NormalizedPoint {
                x: 0.34 + shift_x,
                y: 0.18 + shift_y,
            },
            control_b: NormalizedPoint {
                x: 0.64 + shift_x,
                y: 0.76 + shift_y,
            },
        }),
    ]
}

fn aperture_arc_primitives(shift_x: f32, shift_y: f32) -> Vec<Primitive> {
    vec![
        Primitive::Disk(Disk {
            center: NormalizedPoint {
                x: 0.64 + shift_x,
                y: 0.46 + shift_y,
            },
            radius_x: 0.28,
            radius_y: 0.37,
        }),
        Primitive::Ribbon(Ribbon {
            start: NormalizedPoint {
                x: 0.10,
                y: 0.36 + shift_y,
            },
            end: NormalizedPoint {
                x: 0.90,
                y: 0.74 + shift_y,
            },
            upper_a: NormalizedPoint {
                x: 0.36 + shift_x,
                y: 0.44 + shift_y,
            },
            upper_b: NormalizedPoint {
                x: 0.64 + shift_x,
                y: 0.56 + shift_y,
            },
            return_start: NormalizedPoint {
                x: 0.88,
                y: 0.84 + shift_y,
            },
            return_end: NormalizedPoint {
                x: 0.08,
                y: 0.48 + shift_y,
            },
            lower_a: NormalizedPoint {
                x: 0.60 + shift_x,
                y: 0.68 + shift_y,
            },
            lower_b: NormalizedPoint {
                x: 0.34 + shift_x,
                y: 0.56 + shift_y,
            },
        }),
        Primitive::Disk(Disk {
            center: NormalizedPoint {
                x: 0.50 + shift_x,
                y: 0.54 + shift_y,
            },
            radius_x: 0.06,
            radius_y: 0.08,
        }),
        Primitive::Hairline(CurveStroke {
            start: NormalizedPoint {
                x: 0.34 + shift_x,
                y: 0.22 + shift_y,
            },
            end: NormalizedPoint {
                x: 0.74 + shift_x,
                y: 0.82 + shift_y,
            },
            control_a: NormalizedPoint {
                x: 0.58 + shift_x,
                y: 0.24 + shift_y,
            },
            control_b: NormalizedPoint {
                x: 0.74 + shift_x,
                y: 0.52 + shift_y,
            },
        }),
    ]
}

fn light_planes_primitives(shift_x: f32, shift_y: f32) -> Vec<Primitive> {
    vec![
        Primitive::Arch(Arch {
            left: 0.50 + shift_x,
            right: 0.90 + shift_x,
            spring_y: 0.44 + shift_y,
            bottom_y: 0.94,
        }),
        Primitive::Ribbon(Ribbon {
            start: NormalizedPoint {
                x: 0.16,
                y: 0.20 + shift_y,
            },
            end: NormalizedPoint {
                x: 0.66 + shift_x,
                y: 0.48 + shift_y,
            },
            upper_a: NormalizedPoint {
                x: 0.34,
                y: 0.24 + shift_y,
            },
            upper_b: NormalizedPoint {
                x: 0.52 + shift_x,
                y: 0.34 + shift_y,
            },
            return_start: NormalizedPoint {
                x: 0.62 + shift_x,
                y: 0.88,
            },
            return_end: NormalizedPoint { x: 0.16, y: 0.88 },
            lower_a: NormalizedPoint {
                x: 0.48 + shift_x,
                y: 0.88,
            },
            lower_b: NormalizedPoint { x: 0.30, y: 0.88 },
        }),
        Primitive::Disk(Disk {
            center: NormalizedPoint {
                x: 0.34 + shift_x,
                y: 0.34 + shift_y,
            },
            radius_x: 0.14,
            radius_y: 0.18,
        }),
        Primitive::Hairline(CurveStroke {
            start: NormalizedPoint {
                x: 0.72 + shift_x,
                y: 0.08,
            },
            end: NormalizedPoint {
                x: 0.72 + shift_x,
                y: 0.92,
            },
            control_a: NormalizedPoint {
                x: 0.72 + shift_x,
                y: 0.36,
            },
            control_b: NormalizedPoint {
                x: 0.72 + shift_x,
                y: 0.64,
            },
        }),
    ]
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

fn mirror_point(point: &mut NormalizedPoint) {
    point.x = 1.0 - point.x;
}

fn mirror_primitive(primitive: &mut Primitive) {
    match primitive {
        Primitive::Arch(arch) => {
            let left = 1.0 - arch.right;
            let right = 1.0 - arch.left;
            arch.left = left;
            arch.right = right;
        }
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
        Primitive::Hairline(curve) => {
            mirror_point(&mut curve.start);
            mirror_point(&mut curve.end);
            mirror_point(&mut curve.control_a);
            mirror_point(&mut curve.control_b);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaintRole {
    Stage,
    Ribbon,
    AccentRibbon,
    FocalOrb,
    Hairline,
}

#[derive(Clone, Debug)]
struct PaintedShape {
    role: PaintRole,
    path: Path,
}

#[derive(Clone, Debug)]
struct ArtGeometry {
    hue_seed: u64,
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
    let mut disk_index = 0;
    for primitive in &composition.primitives {
        let (role, path) = match primitive {
            Primitive::Arch(arch) => (PaintRole::Stage, build_arch(arch, bounds)),
            Primitive::Disk(disk) => {
                let role = if disk_index == 0
                    && matches!(composition.motif, CompositionMotif::ApertureArc)
                {
                    PaintRole::Stage
                } else {
                    PaintRole::FocalOrb
                };
                disk_index += 1;
                (role, build_disk(disk, bounds))
            }
            Primitive::Ribbon(ribbon) => {
                let role = if ribbon_index == 0 {
                    PaintRole::Ribbon
                } else {
                    PaintRole::AccentRibbon
                };
                ribbon_index += 1;
                (role, build_ribbon(ribbon, bounds))
            }
            Primitive::Hairline(curve) => (PaintRole::Hairline, build_hairline(curve, bounds)),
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

fn build_arch(arch: &Arch, bounds: Bounds<Pixels>) -> Option<Path> {
    let left_x = bounds.origin.x + bounds.size.width * arch.left;
    let right_x = bounds.origin.x + bounds.size.width * arch.right;
    let spring_y = bounds.origin.y + bounds.size.height * arch.spring_y;
    let bottom_y = bounds.origin.y + bounds.size.height * arch.bottom_y;
    let radius = (right_x - left_x) * 0.5;
    if radius <= px(0.) || bottom_y <= spring_y {
        return None;
    }
    let mut builder = PathBuilder::fill();
    builder.move_to(point(left_x, bottom_y));
    builder.line_to(point(left_x, spring_y));
    builder.arc_to(
        point(radius, radius),
        px(0.),
        false,
        true,
        point(right_x, spring_y),
    );
    builder.line_to(point(right_x, bottom_y));
    builder.close();
    builder.build().ok()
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

fn build_hairline(curve: &CurveStroke, bounds: Bounds<Pixels>) -> Option<Path> {
    let mut builder = PathBuilder::stroke(px(HAIRLINE_WIDTH_PX));
    builder.move_to(map_point(bounds, curve.start));
    builder.cubic_bezier_to(
        map_point(bounds, curve.end),
        map_point(bounds, curve.control_a),
        map_point(bounds, curve.control_b),
    );
    builder.build().ok()
}

fn paint_fill(
    role: PaintRole,
    tone: ArtTone,
    geometry: &ArtGeometry,
    theme: &AppTheme,
) -> Background {
    let cover = theme.curated_cover_gradient(geometry.hue_seed);
    let accent = theme.curated_cover_accent(geometry.hue_seed);
    let hairline = theme.colors.text.primary;
    let muted = theme.colors.text.muted;
    match tone {
        ArtTone::Vivid => match role {
            PaintRole::Stage => cover.opacity(0.92),
            PaintRole::Ribbon => accent.opacity(0.32).into(),
            PaintRole::AccentRibbon => cover.opacity(0.42),
            PaintRole::FocalOrb => accent.opacity(0.78).into(),
            PaintRole::Hairline => hairline.opacity(0.14).into(),
        },
        ArtTone::Soft => match role {
            PaintRole::Stage => cover.opacity(0.76),
            PaintRole::Ribbon => accent.opacity(0.22).into(),
            PaintRole::AccentRibbon => cover.opacity(0.28),
            PaintRole::FocalOrb => accent.opacity(0.54).into(),
            PaintRole::Hairline => hairline.opacity(0.11).into(),
        },
        ArtTone::Muted => match role {
            PaintRole::Stage => muted.opacity(0.20).into(),
            PaintRole::Ribbon => muted.opacity(0.12).into(),
            PaintRole::AccentRibbon => muted.opacity(0.15).into(),
            PaintRole::FocalOrb => muted.opacity(0.28).into(),
            PaintRole::Hairline => muted.opacity(0.18).into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Arch, Composition, CurveStroke, Disk, Primitive, Ribbon};
    use std::collections::HashSet;
    use theme::{ThemePreference, ThemeRegistry};

    fn arch_points(arch: &Arch, points: &mut Vec<(f32, f32)>) {
        let radius = (arch.right - arch.left) * 0.5;
        points.push((arch.left, arch.bottom_y));
        points.push((arch.right, arch.bottom_y));
        points.push((arch.left, arch.spring_y));
        points.push((arch.right, arch.spring_y));
        points.push(((arch.left + arch.right) * 0.5, arch.spring_y - radius));
    }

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

    fn curve_points(curve: &CurveStroke, points: &mut Vec<(f32, f32)>) {
        for point in [curve.start, curve.end, curve.control_a, curve.control_b] {
            points.push((point.x, point.y));
        }
    }

    fn normalized_points(composition: &Composition) -> Vec<(f32, f32)> {
        let mut points = Vec::new();
        for primitive in &composition.primitives {
            match primitive {
                Primitive::Arch(arch) => arch_points(arch, &mut points),
                Primitive::Disk(disk) => disk_points(disk, &mut points),
                Primitive::Ribbon(ribbon) => ribbon_points(ribbon, &mut points),
                Primitive::Hairline(curve) => curve_points(curve, &mut points),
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
            let slot = composition.hue_seed % 12;
            resolved.push((slot, theme.curated_cover_gradient(composition.hue_seed)));
        }
        let distinct: HashSet<_> = resolved.iter().map(|(slot, _)| *slot).collect();
        assert!(
            distinct.len() >= 6,
            "only {} distinct curated palettes",
            distinct.len()
        );
        for (slot, background) in &resolved {
            for (other_slot, other_background) in &resolved {
                if slot == other_slot {
                    assert_eq!(background, other_background);
                }
            }
        }
    }
}
