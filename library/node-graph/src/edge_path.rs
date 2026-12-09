use crate::contracts::{EdgeStyle, GraphPort, Point, PortSide, Rect, Size};

pub(crate) fn port_anchor(node_position: Point, node_size: Size, port: &GraphPort) -> Point {
    let along = match port.side {
        PortSide::Left | PortSide::Right => node_size.height,
        PortSide::Top | PortSide::Bottom => node_size.width,
    };
    let offset = if port.offset_from_end {
        along - port.offset
    } else {
        port.offset
    };
    match port.side {
        PortSide::Left => Point::new(node_position.x, node_position.y + offset),
        PortSide::Right => Point::new(node_position.x + node_size.width, node_position.y + offset),
        PortSide::Top => Point::new(node_position.x + offset, node_position.y),
        PortSide::Bottom => {
            Point::new(node_position.x + offset, node_position.y + node_size.height)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EdgeGeometry {
    pub(crate) style: EdgeStyle,
    pub(crate) from: Point,
    pub(crate) from_side: PortSide,
    pub(crate) to: Point,
    pub(crate) to_side: PortSide,
    pub(crate) points: Vec<Point>,
    pub(crate) samples: Vec<Point>,
    pub(crate) bounds: Rect,
}

impl EdgeGeometry {
    pub(crate) fn compute(
        style: EdgeStyle,
        from: Point,
        from_side: PortSide,
        to: Point,
        to_side: PortSide,
    ) -> EdgeGeometry {
        let points = match style {
            EdgeStyle::Bezier => bezier_points(from, from_side, to, to_side),
            EdgeStyle::Polyline => polyline_points(from, from_side, to),
        };
        let samples = match style {
            EdgeStyle::Bezier => bezier_samples(&points),
            EdgeStyle::Polyline => points.clone(),
        };
        let bounds = bounds_of(&samples);
        EdgeGeometry {
            style,
            from,
            from_side,
            to,
            to_side,
            points,
            samples,
            bounds,
        }
    }

    pub(crate) fn distance_to(&self, point: Point) -> f32 {
        let Some(first) = self.samples.first() else {
            return f32::INFINITY;
        };
        if self.samples.len() == 1 {
            return point_distance(point, *first);
        }
        let mut best = f32::INFINITY;
        for pair in self.samples.windows(2) {
            if let [start, end] = pair {
                let distance = segment_distance(point, *start, *end);
                if distance < best {
                    best = distance;
                }
            }
        }
        best
    }
}

fn bezier_points(from: Point, from_side: PortSide, to: Point, to_side: PortSide) -> Vec<Point> {
    let source_control = control_point(from, from_side, to);
    let target_control = control_point(to, to_side, from);
    vec![from, source_control, target_control, to]
}

fn control_point(start: Point, side: PortSide, other: Point) -> Point {
    match side {
        PortSide::Left | PortSide::Right => Point::new((start.x + other.x) / 2.0, start.y),
        PortSide::Top | PortSide::Bottom => Point::new(start.x, (start.y + other.y) / 2.0),
    }
}

fn bezier_samples(points: &[Point]) -> Vec<Point> {
    let [start, control_a, control_b, end] = points else {
        return points.to_vec();
    };
    let mut samples = Vec::with_capacity(25);
    for step in 0..=24 {
        let t = step as f32 / 24.0;
        let inverse = 1.0 - t;
        let inverse_squared = inverse * inverse;
        let t_squared = t * t;
        samples.push(Point::new(
            inverse_squared * inverse * start.x
                + 3.0 * inverse_squared * t * control_a.x
                + 3.0 * inverse * t_squared * control_b.x
                + t_squared * t * end.x,
            inverse_squared * inverse * start.y
                + 3.0 * inverse_squared * t * control_a.y
                + 3.0 * inverse * t_squared * control_b.y
                + t_squared * t * end.y,
        ));
    }
    samples
}

fn polyline_points(from: Point, from_side: PortSide, to: Point) -> Vec<Point> {
    match from_side {
        PortSide::Left | PortSide::Right => {
            let middle_x = (from.x + to.x) / 2.0;
            vec![
                from,
                Point::new(middle_x, from.y),
                Point::new(middle_x, to.y),
                to,
            ]
        }
        PortSide::Top | PortSide::Bottom => {
            let middle_y = (from.y + to.y) / 2.0;
            vec![
                from,
                Point::new(from.x, middle_y),
                Point::new(to.x, middle_y),
                to,
            ]
        }
    }
}

fn bounds_of(points: &[Point]) -> Rect {
    let Some(first) = points.first() else {
        return Rect::default();
    };
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x;
    let mut max_y = first.y;
    for point in points {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    Rect::from_corners(Point::new(min_x, min_y), Point::new(max_x, max_y))
}

fn point_distance(a: Point, b: Point) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    (dx * dx + dy * dy).sqrt()
}

fn segment_distance(point: Point, start: Point, end: Point) -> f32 {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared == 0.0 {
        0.0
    } else {
        (((point.x - start.x) * dx + (point.y - start.y) * dy) / length_squared).clamp(0.0, 1.0)
    };
    point_distance(point, Point::new(start.x + t * dx, start.y + t * dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32, epsilon: f32) {
        assert!(
            (actual - expected).abs() <= epsilon,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn simple_bezier_controls_match_master() {
        let from = Point::new(0.0, 0.0);
        let to = Point::new(100.0, 50.0);
        let geometry =
            EdgeGeometry::compute(EdgeStyle::Bezier, from, PortSide::Right, to, PortSide::Left);
        assert_eq!(geometry.points.len(), 4);
        assert_eq!(geometry.points[0], from);
        assert_eq!(geometry.points[1], Point::new(50.0, 0.0));
        assert_eq!(geometry.points[2], Point::new(50.0, 50.0));
        assert_eq!(geometry.points[3], to);
        assert_eq!(geometry.samples.len(), 25);
        assert_eq!(geometry.samples.first(), Some(&from));
        assert_eq!(geometry.samples.last(), Some(&to));
    }

    #[test]
    fn polyline_points_follow_source_side() {
        let horizontal = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(100.0, 50.0),
            PortSide::Left,
        );
        assert_eq!(
            horizontal.points,
            vec![
                Point::new(0.0, 0.0),
                Point::new(50.0, 0.0),
                Point::new(50.0, 50.0),
                Point::new(100.0, 50.0),
            ]
        );
        let vertical = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(10.0, 10.0),
            PortSide::Top,
            Point::new(100.0, 50.0),
            PortSide::Bottom,
        );
        assert_eq!(
            vertical.points,
            vec![
                Point::new(10.0, 10.0),
                Point::new(10.0, 30.0),
                Point::new(100.0, 30.0),
                Point::new(100.0, 50.0),
            ]
        );
    }

    #[test]
    fn port_anchor_per_side() {
        let position = Point::new(10.0, 20.0);
        let size = Size::new(100.0, 50.0);
        let port = |side, offset_from_end| GraphPort {
            side,
            offset: 15.0,
            offset_from_end,
            ..GraphPort::default()
        };
        let cases = [
            (PortSide::Left, false, Point::new(10.0, 35.0)),
            (PortSide::Right, false, Point::new(110.0, 35.0)),
            (PortSide::Top, false, Point::new(25.0, 20.0)),
            (PortSide::Bottom, false, Point::new(25.0, 70.0)),
            (PortSide::Left, true, Point::new(10.0, 55.0)),
            (PortSide::Right, true, Point::new(110.0, 55.0)),
            (PortSide::Top, true, Point::new(95.0, 20.0)),
            (PortSide::Bottom, true, Point::new(95.0, 70.0)),
        ];
        for (side, from_end, expected) in cases {
            assert_eq!(port_anchor(position, size, &port(side, from_end)), expected);
        }
    }

    #[test]
    fn distance_to_path_respects_samples() {
        let geometry = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(100.0, 0.0),
            PortSide::Left,
        );
        assert_close(geometry.distance_to(Point::new(25.0, 0.0)), 0.0, 1e-4);
        assert_close(geometry.distance_to(Point::new(25.0, 10.0)), 10.0, 1e-4);
        assert_close(geometry.distance_to(Point::new(120.0, 0.0)), 20.0, 1e-4);
        assert_close(geometry.distance_to(Point::new(-5.0, 0.0)), 5.0, 1e-4);
    }
}
