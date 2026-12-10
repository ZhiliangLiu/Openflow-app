extern crate gpui_kit as gpui;
use gpui_kit::component::Size;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Hsla, ImageSource, IntoElement, ObjectFit, ParentElement, Pixels,
    RenderOnce, SharedString, Size as Dimensions, Styled as _, StyledImage as _, Window, canvas,
    div, fill, img, point,
};
use theme::{AppTheme, TypographyRole};

use crate::design::status::StatusBadge;
use crate::design::typography;

use super::generative_art::{ArtTone, GenerativeArt};

const FNV_OFFSET_BASIS: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;
const COVER_ASPECT: f32 = 4.0 / 3.0;
const DOT_OPACITY: f32 = 0.40;
const MONOGRAM_OPACITY: f32 = 0.7;

fn cover_seed(project_id: &str) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for byte in project_id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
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
        let (radius, gap, text_primary) = {
            let theme = cx.global::<AppTheme>();
            (
                theme.style.radius.card,
                theme.style.size_metrics(Size::Medium).gap,
                theme.colors.text.primary,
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
                cover.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .child(GenerativeArt::new(seed).tone(ArtTone::Soft)),
                )
            })
            .when_some(image, |cover, image| {
                cover.child(img(image).object_fit(ObjectFit::Cover).size_full())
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
                cover.child(div().absolute().top(gap).right(gap).child(status))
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
        let (wash, grid_color, grid_size, dot_size) = {
            let theme = cx.global::<AppTheme>();
            (
                theme.hero_wash(),
                theme.colors.canvas.grid,
                theme.style.canvas.grid_size,
                theme.style.canvas.grid_dot,
            )
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .h_full()
            .overflow_hidden()
            .child(div().absolute().top_0().left_0().size_full().bg(wash[0]))
            .child(div().absolute().top_0().left_0().size_full().bg(wash[1]))
            .child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _, window, _cx| {
                        paint_dots(bounds, grid_color, grid_size, dot_size, window);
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

fn dot_opacity(normalized_distance: f32) -> f32 {
    DOT_OPACITY * (1.0 - normalized_distance).clamp(0.0, 1.0)
}

fn paint_dots(bounds: Bounds<Pixels>, color: Hsla, grid: Pixels, dot: Pixels, window: &mut Window) {
    if bounds.size.width <= Pixels::ZERO
        || bounds.size.height <= Pixels::ZERO
        || grid <= Pixels::ZERO
        || dot <= Pixels::ZERO
    {
        return;
    }
    let center = bounds.center();
    let half_width: f32 = (bounds.size.width / 2.0).into();
    let half_height: f32 = (bounds.size.height / 2.0).into();
    let half_diagonal = (half_width * half_width + half_height * half_height).sqrt();
    if half_diagonal <= f32::EPSILON {
        return;
    }
    let columns = (half_width / f32::from(grid)).ceil() as i32;
    let rows = (half_height / f32::from(grid)).ceil() as i32;
    let half_dot = dot / 2.0;
    let right = bounds.origin.x + bounds.size.width;
    let bottom = bounds.origin.y + bounds.size.height;
    for column in -columns..=columns {
        for row in -rows..=rows {
            let dot_center = point(
                center.x + grid * column as f32,
                center.y + grid * row as f32,
            );
            if dot_center.x < bounds.origin.x
                || dot_center.x > right
                || dot_center.y < bounds.origin.y
                || dot_center.y > bottom
            {
                continue;
            }
            let delta_x: f32 = (dot_center.x - center.x).into();
            let delta_y: f32 = (dot_center.y - center.y).into();
            let distance = (delta_x * delta_x + delta_y * delta_y).sqrt() / half_diagonal;
            let opacity = dot_opacity(distance);
            if opacity <= 0.0 {
                continue;
            }
            let origin = point(dot_center.x - half_dot, dot_center.y - half_dot);
            window.paint_quad(
                fill(
                    Bounds::new(origin, Dimensions::new(dot, dot)),
                    color.opacity(opacity),
                )
                .corner_radii(half_dot),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cover_seed, dot_opacity};
    use std::collections::HashSet;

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
    fn backdrop_dot_opacity_falls_toward_corners() {
        assert!((dot_opacity(0.0) - 0.40).abs() < 1e-6);
        assert!((dot_opacity(0.5) - 0.20).abs() < 1e-6);
        assert_eq!(dot_opacity(1.0), 0.0);
        assert_eq!(dot_opacity(2.0), 0.0);
        assert!(dot_opacity(0.75) < dot_opacity(0.25));
    }
}
