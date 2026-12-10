use crate::contracts::{EdgeStyle, GraphPort, Point, PortSide, Rect, Size};

const SAMPLE_INTERVALS: usize = 24;
const MIN_CONTROL_EXTENT: f32 = 1.0;
const CONTROL_EXTENT_RATIO: f32 = 0.40;
const LEAD_RULE_RATIO: f32 = 0.40;
const CORNER_RADIUS: f32 = 8.0;
const CORNER_KAPPA: f32 = 0.5522848;
const DETOUR_LEAD_RATIO: f32 = 3.0;
const DETOUR_LEAD_INSET: f32 = 8.0;
const CORRIDOR_INSET: f32 = 12.0;
const MIN_PIECE_LENGTH: f32 = 0.01;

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
        Self::compute_between(style, from, from_side, to, to_side, None, None)
    }

    pub(crate) fn compute_between(
        style: EdgeStyle,
        from: Point,
        from_side: PortSide,
        to: Point,
        to_side: PortSide,
        from_rect: Option<Rect>,
        to_rect: Option<Rect>,
    ) -> EdgeGeometry {
        let points = match style {
            EdgeStyle::Bezier => bezier_points(from, from_side, to, to_side, from_rect, to_rect),
            EdgeStyle::Polyline => polyline_points(from, from_side, to),
        };
        let samples = match style {
            EdgeStyle::Bezier => bezier_samples(&points),
            EdgeStyle::Polyline => points.clone(),
        };
        let bounds = bounds_of(&points);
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

fn bezier_points(
    from: Point,
    from_side: PortSide,
    to: Point,
    to_side: PortSide,
    from_rect: Option<Rect>,
    to_rect: Option<Rect>,
) -> Vec<Point> {
    if from_side == PortSide::Right && to_side == PortSide::Left && to.x > from.x {
        let extent = control_extent(from, to);
        if extent <= to.x - from.x {
            return vec![
                from,
                Point::new(from.x + extent, from.y),
                Point::new(to.x - extent, to.y),
                to,
            ];
        }
        return detour_points(from, to, from_rect, to_rect, extent);
    }
    if from_side == PortSide::Right && to_side == PortSide::Left {
        return detour_points(from, to, from_rect, to_rect, control_extent(from, to));
    }
    vec![
        from,
        control_point(from, from_side, to),
        control_point(to, to_side, from),
        to,
    ]
}

fn control_extent(from: Point, to: Point) -> f32 {
    let dx = (to.x - from.x).abs();
    let dy = to.y - from.y;
    (dx * 0.5)
        .max(CONTROL_EXTENT_RATIO * (dx * dx + dy * dy).sqrt())
        .max(MIN_CONTROL_EXTENT)
}

fn detour_points(
    from: Point,
    to: Point,
    from_rect: Option<Rect>,
    to_rect: Option<Rect>,
    extent: f32,
) -> Vec<Point> {
    let from_rect = from_rect.unwrap_or_else(|| Rect::new(from, Size::default()));
    let to_rect = to_rect.unwrap_or_else(|| Rect::new(to, Size::default()));
    let lead = extent * DETOUR_LEAD_RATIO + DETOUR_LEAD_INSET;
    let right_lead_x = (from.x + lead).max(to_rect.right() + CORRIDOR_INSET);
    let left_lead_x = (to.x - lead).min(from_rect.origin.x - CORRIDOR_INSET);
    let corridor_y = from_rect.origin.y.min(to_rect.origin.y) - CORRIDOR_INSET;
    let vertices = [
        from,
        Point::new(right_lead_x, from.y),
        Point::new(right_lead_x, corridor_y),
        Point::new(left_lead_x, corridor_y),
        Point::new(left_lead_x, to.y),
        to,
    ];
    rounded_chain(&vertices, CORNER_RADIUS)
}

fn rounded_chain(vertices: &[Point], limit: f32) -> Vec<Point> {
    let Some(first) = vertices.first() else {
        return Vec::new();
    };
    let mut points = vec![*first];
    let mut cursor = *first;
    for index in 1..vertices.len().saturating_sub(1) {
        let corner = vertices[index];
        let Some(previous) = index.checked_sub(1).and_then(|slot| vertices.get(slot)) else {
            return Vec::new();
        };
        let Some(next) = vertices.get(index + 1) else {
            return Vec::new();
        };
        let incoming = point_distance(*previous, corner);
        let outgoing = point_distance(corner, *next);
        let Some(incoming_direction) = unit_direction(*previous, corner) else {
            continue;
        };
        let Some(outgoing_direction) = unit_direction(corner, *next) else {
            continue;
        };
        let radius = limit.min(incoming * 0.5).min(outgoing * 0.5);
        if radius <= MIN_PIECE_LENGTH {
            push_straight(&mut points, cursor, corner);
            cursor = corner;
            continue;
        }
        let start = Point::new(
            corner.x - incoming_direction.x * radius,
            corner.y - incoming_direction.y * radius,
        );
        let end = Point::new(
            corner.x + outgoing_direction.x * radius,
            corner.y + outgoing_direction.y * radius,
        );
        push_straight(&mut points, cursor, start);
        let control_a = Point::new(
            start.x + incoming_direction.x * radius * CORNER_KAPPA,
            start.y + incoming_direction.y * radius * CORNER_KAPPA,
        );
        let control_b = Point::new(
            end.x - outgoing_direction.x * radius * CORNER_KAPPA,
            end.y - outgoing_direction.y * radius * CORNER_KAPPA,
        );
        points.push(control_a);
        points.push(control_b);
        points.push(end);
        cursor = end;
    }
    if let Some(last) = vertices.last() {
        push_straight(&mut points, cursor, *last);
    }
    points
}

fn push_straight(points: &mut Vec<Point>, start: Point, end: Point) {
    if point_distance(start, end) <= MIN_PIECE_LENGTH {
        points.push(end);
        return;
    }
    let control_a = Point::new(
        start.x + (end.x - start.x) / 3.0,
        start.y + (end.y - start.y) / 3.0,
    );
    let control_b = Point::new(
        start.x + (end.x - start.x) * 2.0 / 3.0,
        start.y + (end.y - start.y) * 2.0 / 3.0,
    );
    points.push(control_a);
    points.push(control_b);
    points.push(end);
}

fn unit_direction(start: Point, end: Point) -> Option<Point> {
    let length = point_distance(start, end);
    if length <= MIN_PIECE_LENGTH {
        return None;
    }
    Some(Point::new(
        (end.x - start.x) / length,
        (end.y - start.y) / length,
    ))
}

fn control_point(start: Point, side: PortSide, other: Point) -> Point {
    match side {
        PortSide::Left | PortSide::Right => Point::new((start.x + other.x) / 2.0, start.y),
        PortSide::Top | PortSide::Bottom => Point::new(start.x, (start.y + other.y) / 2.0),
    }
}

fn bezier_samples(points: &[Point]) -> Vec<Point> {
    let Some(start) = points.first() else {
        return points.to_vec();
    };
    let mut samples = vec![*start];
    let mut cursor = *start;
    let mut index = 1;
    while points.len() >= index + 3 {
        let Some(control_a) = points.get(index) else {
            break;
        };
        let Some(control_b) = points.get(index + 1) else {
            break;
        };
        let Some(end) = points.get(index + 2) else {
            break;
        };
        for step in 1..=SAMPLE_INTERVALS {
            let t = step as f32 / SAMPLE_INTERVALS as f32;
            samples.push(cubic_point(cursor, *control_a, *control_b, *end, t));
        }
        cursor = *end;
        index += 3;
    }
    samples
}

fn cubic_point(start: Point, control_a: Point, control_b: Point, end: Point, t: f32) -> Point {
    let inverse = 1.0 - t;
    let inverse_squared = inverse * inverse;
    let t_squared = t * t;
    Point::new(
        inverse_squared * inverse * start.x
            + 3.0 * inverse_squared * t * control_a.x
            + 3.0 * inverse * t_squared * control_b.x
            + t_squared * t * end.x,
        inverse_squared * inverse * start.y
            + 3.0 * inverse_squared * t * control_a.y
            + 3.0 * inverse * t_squared * control_b.y
            + t_squared * t * end.y,
    )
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
pub(crate) fn lead_rule_satisfied(geometry: &EdgeGeometry) -> bool {
    let Some(start) = geometry.samples.first() else {
        return false;
    };
    let Some(end) = geometry.samples.last() else {
        return false;
    };
    let endpoint_distance = point_distance(*start, *end);
    if endpoint_distance <= MIN_PIECE_LENGTH {
        return true;
    }
    let Some(first_control) = geometry.points.get(1) else {
        return false;
    };
    let Some(last_control) = geometry
        .points
        .len()
        .checked_sub(2)
        .and_then(|slot| geometry.points.get(slot))
    else {
        return false;
    };
    let required = endpoint_distance * LEAD_RULE_RATIO - MIN_PIECE_LENGTH;
    point_distance(*start, *first_control) >= required
        && point_distance(*last_control, *end) >= required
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

    fn inner_samples(geometry: &EdgeGeometry, rect: Rect) -> usize {
        geometry
            .samples
            .iter()
            .filter(|sample| {
                sample.x > rect.origin.x
                    && sample.x < rect.right()
                    && sample.y > rect.origin.y
                    && sample.y < rect.bottom()
            })
            .count()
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
    fn right_to_left_cubics_leave_cards_horizontally() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(300.0, 40.0), Size::new(100.0, 50.0));
        let forward = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 25.0),
            PortSide::Right,
            Point::new(300.0, 65.0),
            PortSide::Left,
            Some(source),
            Some(target),
        );
        assert_eq!(forward.points[0], Point::new(100.0, 25.0));
        assert_eq!(forward.points.last(), Some(&Point::new(300.0, 65.0)));
        assert_eq!(forward.points[1].y, 25.0);
        assert_eq!(forward.points[2].y, 65.0);
        assert!(forward.points[1].x > 100.0 && forward.points[2].x < 300.0);
        assert_eq!(inner_samples(&forward, source), 0);
        assert_eq!(inner_samples(&forward, target), 0);

        let left_target = Rect::new(Point::new(-200.0, 40.0), Size::new(100.0, 50.0));
        let reverse = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 25.0),
            PortSide::Right,
            Point::new(-200.0, 65.0),
            PortSide::Left,
            Some(source),
            Some(left_target),
        );
        assert_eq!(reverse.points[0], Point::new(100.0, 25.0));
        assert_eq!(reverse.points.last(), Some(&Point::new(-200.0, 65.0)));
        assert!(reverse.points.len() > 4);
        assert_eq!(inner_samples(&reverse, source), 0);
        assert_eq!(inner_samples(&reverse, left_target), 0);
        assert!(lead_rule_satisfied(&reverse));

        let below = Rect::new(Point::new(100.0, 200.0), Size::new(100.0, 50.0));
        let equal_x = EdgeGeometry::compute_between(
            EdgeStyle::Bezier,
            Point::new(100.0, 25.0),
            PortSide::Right,
            Point::new(100.0, 225.0),
            PortSide::Left,
            Some(source),
            Some(below),
        );
        assert_eq!(equal_x.points[0], Point::new(100.0, 25.0));
        assert_eq!(equal_x.points.last(), Some(&Point::new(100.0, 225.0)));
        assert!(equal_x.points.len() > 4);
        assert_eq!(inner_samples(&equal_x, source), 0);
        assert_eq!(inner_samples(&equal_x, below), 0);

        for geometry in [&forward, &reverse, &equal_x] {
            for sample in &geometry.samples {
                assert!(geometry.bounds.inflate(0.001).contains(*sample));
            }
            let midpoint = geometry.samples[geometry.samples.len() / 2];
            assert_close(geometry.distance_to(midpoint), 0.0, 1e-3);
        }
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
        let port = |side, offset_from_end| {
            let mut port = GraphPort::default();
            port.side = side;
            port.offset = 15.0;
            port.offset_from_end = offset_from_end;
            port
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
