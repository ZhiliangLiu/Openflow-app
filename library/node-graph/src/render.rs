use gpui_kit::BorderStyle;
use gpui_kit::Bounds;
use gpui_kit::Corners;
use gpui_kit::Hsla;
use gpui_kit::PathBuilder;
use gpui_kit::Pixels;
use gpui_kit::Size as PixelSize;
use gpui_kit::Window;
use gpui_kit::fill;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::quad;
use gpui_kit::transparent_black;
use theme::AppTheme;
use theme::Elevation;

use crate::contracts::EdgeStyle;
use crate::contracts::GridStyle;
use crate::contracts::Point;
use crate::contracts::PortSide;
use crate::contracts::Rect;
use crate::contracts::Size;
use crate::contracts::Viewport;
use crate::edge_path::EdgeGeometry;
use crate::interaction::ConnectionPreview;
use crate::spatial::PortHit;
use crate::viewport::screen_to_world;
use crate::viewport::world_to_screen;

type PixelPoint = gpui_kit::Point<Pixels>;

pub(crate) const OVERSCAN_PX: f32 = 200.0;
pub(crate) const PORT_DIAMETER_PX: f32 = 8.0;
pub(crate) const MIN_GRID_SPACING_PX: f32 = 12.0;

pub(crate) fn grid_spacing(grid_size: f32, zoom: f32) -> f32 {
    if !grid_size.is_finite() || grid_size <= 0.0 {
        return grid_size;
    }
    let mut spacing = grid_size;
    while spacing * zoom < MIN_GRID_SPACING_PX {
        let doubled = spacing * 2.0;
        if !doubled.is_finite() {
            break;
        }
        spacing = doubled;
    }
    spacing
}

pub(crate) fn grid_dots(view: Size, viewport: Viewport, spacing_world: f32) -> Vec<Point> {
    if !spacing_world.is_finite() || spacing_world <= 0.0 {
        return Vec::new();
    }
    let top_left = screen_to_world(viewport, Point::new(0.0, 0.0));
    let bottom_right = screen_to_world(viewport, Point::new(view.width, view.height));
    let start_x = (top_left.x / spacing_world).floor() * spacing_world;
    let start_y = (top_left.y / spacing_world).floor() * spacing_world;
    let mut dots = Vec::new();
    let mut y = start_y;
    while y <= bottom_right.y {
        let mut x = start_x;
        while x <= bottom_right.x {
            dots.push(Point::new(x, y));
            x += spacing_world;
        }
        y += spacing_world;
    }
    dots
}

pub(crate) fn paint_background(
    bounds: Bounds<Pixels>,
    viewport: Viewport,
    grid: GridStyle,
    theme: &AppTheme,
    window: &mut Window,
) {
    window.paint_quad(fill(bounds, theme.colors.surface.canvas));
    if grid == GridStyle::Hidden {
        return;
    }
    let grid_size = f32::from(theme.style.canvas.grid_size);
    if !grid_size.is_finite() || grid_size <= 0.0 {
        return;
    }
    let spacing = grid_spacing(grid_size, viewport.zoom);
    let view = Size::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
    let diameter = f32::from(theme.style.canvas.grid_dot);
    let radius = diameter / 2.0;
    for dot in grid_dots(view, viewport, spacing) {
        let screen = world_to_screen(viewport, dot);
        let center = point(
            bounds.origin.x + px(screen.x),
            bounds.origin.y + px(screen.y),
        );
        let dot_bounds = Bounds::new(
            point(center.x - px(radius), center.y - px(radius)),
            PixelSize::new(px(diameter), px(diameter)),
        );
        window.paint_quad(fill(dot_bounds, theme.colors.canvas.grid).corner_radii(px(radius)));
    }
}

pub(crate) fn paint_edge(
    geometry: &EdgeGeometry,
    viewport: Viewport,
    origin: PixelPoint,
    width: Pixels,
    color: Hsla,
    window: &mut Window,
) -> bool {
    let Some(first) = geometry.samples.first() else {
        return false;
    };
    let mut builder = PathBuilder::stroke(width);
    builder.move_to(screen_point(*first, viewport, origin));
    match geometry.style {
        EdgeStyle::Bezier => {
            let [_, control_a, control_b, end] = geometry.points.as_slice() else {
                return false;
            };
            builder.cubic_bezier_to(
                screen_point(*end, viewport, origin),
                screen_point(*control_a, viewport, origin),
                screen_point(*control_b, viewport, origin),
            );
        }
        EdgeStyle::Polyline => {
            for sample in geometry.points.iter().skip(1) {
                builder.line_to(screen_point(*sample, viewport, origin));
            }
        }
    }
    match builder.build() {
        Ok(path) => {
            window.paint_path(path, color);
            true
        }
        Err(_) => false,
    }
}

pub(crate) fn paint_node_frame(
    bounds: Bounds<Pixels>,
    zoom: f32,
    selected: bool,
    theme: &AppTheme,
    window: &mut Window,
) {
    let radius = px(f32::from(theme.style.radius.md) * zoom);
    let corners = Corners::all(radius);
    let shadows = theme.shadow(Elevation::Node);
    window.paint_drop_shadows(bounds, corners, &shadows);
    window.paint_quad(fill(bounds, theme.colors.surface.node).corner_radii(corners));
    if selected {
        window.paint_quad(fill(bounds, theme.colors.state.selected).corner_radii(corners));
    }
    window.paint_inset_shadows(bounds, corners, &shadows);
    let border_color = if selected {
        theme.colors.canvas.edge_active
    } else {
        theme.colors.border.default
    };
    window.paint_quad(
        fill(bounds, transparent_black())
            .corner_radii(corners)
            .border_widths(px(f32::from(theme.style.border.width)))
            .border_color(border_color),
    );
}

pub(crate) fn paint_ports(ports: &[PixelPoint], theme: &AppTheme, window: &mut Window) {
    let radius = px(PORT_DIAMETER_PX / 2.0);
    for port in ports {
        let bounds = Bounds::new(
            point(port.x - radius, port.y - radius),
            PixelSize::new(px(PORT_DIAMETER_PX), px(PORT_DIAMETER_PX)),
        );
        window.paint_quad(fill(bounds, theme.colors.canvas.port).corner_radii(radius));
    }
}

pub(crate) fn paint_connection_preview(
    from: &PortHit,
    preview: &ConnectionPreview,
    target: Option<&PortHit>,
    viewport: Viewport,
    origin: PixelPoint,
    theme: &AppTheme,
    window: &mut Window,
) -> bool {
    let (end, end_side) = match target {
        Some(hit) => (hit.position, hit.side),
        None => (preview.end, opposite_side(from.side)),
    };
    let geometry =
        EdgeGeometry::compute(EdgeStyle::Bezier, from.position, from.side, end, end_side);
    paint_edge(
        &geometry,
        viewport,
        origin,
        px(f32::from(theme.style.canvas.edge_active_width)),
        theme.colors.canvas.edge_active,
        window,
    )
}

pub(crate) fn paint_marquee(
    marquee: Rect,
    viewport: Viewport,
    origin: PixelPoint,
    theme: &AppTheme,
    window: &mut Window,
) {
    let top_left = world_to_screen(viewport, Point::new(marquee.origin.x, marquee.origin.y));
    let bottom_right = world_to_screen(viewport, Point::new(marquee.right(), marquee.bottom()));
    let bounds = Bounds::new(
        point(origin.x + px(top_left.x), origin.y + px(top_left.y)),
        PixelSize::new(
            px(bottom_right.x - top_left.x),
            px(bottom_right.y - top_left.y),
        ),
    );
    window.paint_quad(fill(bounds, theme.colors.state.selected));
    window.paint_quad(quad(
        bounds,
        0.0,
        transparent_black(),
        px(1.0),
        theme.colors.canvas.edge_active,
        BorderStyle::Solid,
    ));
}

fn opposite_side(side: PortSide) -> PortSide {
    match side {
        PortSide::Top => PortSide::Bottom,
        PortSide::Right => PortSide::Left,
        PortSide::Bottom => PortSide::Top,
        PortSide::Left => PortSide::Right,
    }
}

fn screen_point(world: Point, viewport: Viewport, origin: PixelPoint) -> PixelPoint {
    let screen = world_to_screen(viewport, world);
    point(origin.x + px(screen.x), origin.y + px(screen.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_spacing_doubles_below_minimum() {
        assert_eq!(grid_spacing(16.0, 0.2), 64.0);
        assert_eq!(grid_spacing(16.0, 1.0), 16.0);
    }

    #[test]
    fn grid_dots_align_to_world_multiples() {
        let viewport = Viewport {
            offset: Point::new(10.0, 20.0),
            zoom: 2.0,
        };
        let dots = grid_dots(Size::new(200.0, 100.0), viewport, 16.0);
        assert!(!dots.is_empty());
        for dot in dots {
            assert_eq!(dot.x % 16.0, 0.0);
            assert_eq!(dot.y % 16.0, 0.0);
        }
    }
}
