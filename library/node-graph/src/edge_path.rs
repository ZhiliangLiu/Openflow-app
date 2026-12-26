use std::ops::Deref;
use std::sync::OnceLock;

use crate::contracts::{EdgeStyle, GraphPort, Point, PortSide, Rect, Size};

const MIN_SAMPLE_INTERVALS: usize = 24;
const MIN_BENT_INTERVALS: usize = 12;
const MAX_SAMPLE_INTERVALS: usize = 64;
const SAMPLE_LENGTH: f32 = 32.0;
const HANDLE_RATIO: f32 = 0.5;
const MIN_HANDLE: f32 = 24.0;
const MAX_HANDLE: f32 = 240.0;
const CARD_CLEARANCE: f32 = 12.0;
const LINE_CLEARANCE: f32 = 6.0;
const SEEN_MARGIN: f32 = CARD_CLEARANCE + 1.0;
const LANE_STEP: f32 = 6.0;
const NEAR_LEVEL_REACH: f32 = 160.0;
const MAX_LEVELS: usize = 5;
const MAX_SPAN_VISITS: usize = 32;
const ENDPOINT_STEP: f32 = 4.0;
const MAX_ENDPOINT_SPREAD: f32 = 24.0;
const DIRECTION_GAP: f32 = 16.0;
const PIECE_LENGTH: f32 = 160.0;
const MAX_PIECES: usize = 8;
const PIECE_SEGMENTS: usize = 12;
pub(crate) const ROUTE_REACH: f32 = 480.0;
pub(crate) const ROUTE_LANES: u32 = 4;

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
    let offset = offset.clamp(0.0, along.max(0.0));
    match port.side {
        PortSide::Left => Point::new(node_position.x, node_position.y + offset),
        PortSide::Right => Point::new(node_position.x + node_size.width, node_position.y + offset),
        PortSide::Top => Point::new(node_position.x + offset, node_position.y),
        PortSide::Bottom => {
            Point::new(node_position.x + offset, node_position.y + node_size.height)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EdgeHitDetail {
    Full,
    SimplifiedBezier,
    OrthogonalFast,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeEnds {
    pub(crate) from: Point,
    pub(crate) from_side: PortSide,
    pub(crate) to: Point,
    pub(crate) to_side: PortSide,
}

impl EdgeEnds {
    pub(crate) fn attached(self, from_rect: Rect, to_rect: Rect) -> EdgeEnds {
        if self.from_side != PortSide::Right || self.to_side != PortSide::Left {
            return self;
        }
        let overlap =
            from_rect.right().min(to_rect.right()) - from_rect.origin.x.max(to_rect.origin.x);
        let narrower = from_rect.size.width.min(to_rect.size.width);
        if overlap > 0.0 && overlap * 2.0 >= narrower {
            if from_rect.bottom() <= to_rect.origin.y {
                return EdgeEnds {
                    from: Point::new(from_rect.center().x, from_rect.bottom()),
                    from_side: PortSide::Bottom,
                    to: Point::new(to_rect.center().x, to_rect.origin.y),
                    to_side: PortSide::Top,
                };
            }
            if to_rect.bottom() <= from_rect.origin.y {
                return EdgeEnds {
                    from: Point::new(from_rect.center().x, from_rect.origin.y),
                    from_side: PortSide::Top,
                    to: Point::new(to_rect.center().x, to_rect.bottom()),
                    to_side: PortSide::Bottom,
                };
            }
        } else if to_rect.right() <= from_rect.origin.x {
            return EdgeEnds {
                from: Point::new(from_rect.origin.x, self.from.y),
                from_side: PortSide::Left,
                to: Point::new(to_rect.right(), self.to.y),
                to_side: PortSide::Right,
            };
        }
        self
    }

    pub(crate) fn spread(
        self,
        from_rect: Rect,
        to_rect: Rect,
        from_offset: f32,
        to_offset: f32,
    ) -> EdgeEnds {
        EdgeEnds {
            from: slide_along_side(self.from, self.from_side, from_rect, from_offset),
            to: slide_along_side(self.to, self.to_side, to_rect, to_offset),
            ..self
        }
    }
}

fn slide_along_side(anchor: Point, side: PortSide, rect: Rect, offset: f32) -> Point {
    match side {
        PortSide::Left | PortSide::Right => Point::new(
            anchor.x,
            (anchor.y + offset).max(rect.origin.y).min(rect.bottom()),
        ),
        PortSide::Top | PortSide::Bottom => Point::new(
            (anchor.x + offset).max(rect.origin.x).min(rect.right()),
            anchor.y,
        ),
    }
}

pub(crate) fn position_on_side(anchor: Point, side: PortSide) -> f32 {
    match side {
        PortSide::Left | PortSide::Right => anchor.y,
        PortSide::Top | PortSide::Bottom => anchor.x,
    }
}

pub(crate) fn departure_slope(anchor: Point, side: PortSide, other: Point) -> f32 {
    let (along, across) = match side {
        PortSide::Left | PortSide::Right => (other.x - anchor.x, other.y - anchor.y),
        PortSide::Top | PortSide::Bottom => (other.y - anchor.y, other.x - anchor.x),
    };
    let handle = handle_length(along, across).max(1.0);
    across / (handle * handle)
}

fn side_range(side: PortSide, rect: Rect) -> (f32, f32) {
    match side {
        PortSide::Left | PortSide::Right => (rect.origin.y, rect.size.height),
        PortSide::Top | PortSide::Bottom => (rect.origin.x, rect.size.width),
    }
}

pub(crate) fn runs_backward(side: PortSide, outgoing: bool) -> bool {
    outgoing == matches!(side, PortSide::Left | PortSide::Top)
}

pub(crate) fn backward_shift(
    anchor: Point,
    side: PortSide,
    rect: Rect,
    (first, last): (f32, f32),
    (backward_first, backward_last): (f32, f32),
    after: bool,
) -> f32 {
    let (start, length) = side_range(side, rect);
    let anchor = position_on_side(anchor, side);
    let shift = |after: bool| {
        let wanted = if after {
            last + DIRECTION_GAP - backward_first
        } else {
            first - DIRECTION_GAP - backward_last
        };
        let kept = wanted
            .min(start + length - anchor - backward_last)
            .max(start - anchor - backward_first);
        (kept, (kept - wanted).abs())
    };
    let preferred = shift(after);
    let other = shift(!after);
    if other.1 < preferred.1 {
        other.0
    } else {
        preferred.0
    }
}

pub(crate) fn endpoint_offset(
    anchor: Point,
    side: PortSide,
    rect: Rect,
    position: usize,
    count: usize,
) -> f32 {
    let gaps = count.saturating_sub(1) as f32;
    if gaps <= 0.0 {
        return 0.0;
    }
    let (start, length) = side_range(side, rect);
    let total = (gaps * ENDPOINT_STEP).min(MAX_ENDPOINT_SPREAD).min(length);
    let anchor = position_on_side(anchor, side);
    let first = (anchor - total * 0.5)
        .min(start + length - total)
        .max(start);
    first - anchor + total * position as f32 / gaps
}

#[derive(Clone, Debug)]
pub(crate) struct Samples {
    curve: Vec<Point>,
    taken: OnceLock<Vec<Point>>,
}

impl Samples {
    fn along(curve: &[Point]) -> Samples {
        Samples {
            curve: curve.to_vec(),
            taken: OnceLock::new(),
        }
    }
}

impl From<Vec<Point>> for Samples {
    fn from(points: Vec<Point>) -> Samples {
        Samples {
            curve: Vec::new(),
            taken: points.into(),
        }
    }
}

impl Deref for Samples {
    type Target = [Point];

    fn deref(&self) -> &[Point] {
        self.taken.get_or_init(|| bezier_samples(&self.curve))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EdgeGeometry {
    pub(crate) style: EdgeStyle,
    pub(crate) from: Point,
    pub(crate) from_side: PortSide,
    pub(crate) to: Point,
    pub(crate) to_side: PortSide,
    pub(crate) points: Vec<Point>,
    pub(crate) samples: Samples,
    pub(crate) bounds: Rect,
    pub(crate) obstacle_area: Option<Rect>,
}

impl PartialEq for EdgeGeometry {
    fn eq(&self, other: &Self) -> bool {
        self.style == other.style
            && self.from == other.from
            && self.from_side == other.from_side
            && self.to == other.to
            && self.to_side == other.to_side
            && self.points == other.points
            && self.obstacle_area == other.obstacle_area
    }
}

impl EdgeGeometry {
    pub(crate) fn compute(
        style: EdgeStyle,
        from: Point,
        from_side: PortSide,
        to: Point,
        to_side: PortSide,
    ) -> EdgeGeometry {
        let ends = EdgeEnds {
            from,
            from_side,
            to,
            to_side,
        };
        Self::routed(style, ends, 0, |_| Vec::new())
    }

    pub(crate) fn routed(
        style: EdgeStyle,
        ends: EdgeEnds,
        lane: u32,
        cards_in: impl Fn(Rect) -> Vec<Rect>,
    ) -> EdgeGeometry {
        let (points, obstacle_area) = match style {
            EdgeStyle::Bezier | EdgeStyle::Dashed => route_curve(ends, lane, cards_in),
            EdgeStyle::Polyline => (
                elbow_points(ends.from, ends.from_side, ends.to).to_vec(),
                None,
            ),
        };
        let samples = match style {
            EdgeStyle::Bezier | EdgeStyle::Dashed => Samples::along(&points),
            EdgeStyle::Polyline => points.clone().into(),
        };
        EdgeGeometry {
            style,
            from: ends.from,
            from_side: ends.from_side,
            to: ends.to,
            to_side: ends.to_side,
            bounds: bounds_of(&points),
            points,
            samples,
            obstacle_area,
        }
    }

    pub(crate) fn elbow(&self) -> [Point; 4] {
        elbow_points(self.from, self.from_side, self.to)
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

    pub(crate) fn distance_to_with_detail(&self, point: Point, detail: EdgeHitDetail) -> f32 {
        match detail {
            EdgeHitDetail::Full => self.distance_to(point),
            EdgeHitDetail::SimplifiedBezier => match self.style {
                EdgeStyle::Bezier => {
                    let Some(first) = self.points.first().copied() else {
                        return f32::INFINITY;
                    };
                    let mut previous = first;
                    let mut best = f32::INFINITY;
                    let mut index = 1;
                    let mut found_segment = false;
                    while self.points.len() >= index + 3 {
                        if let Some(end) = self.points.get(index + 2).copied() {
                            let distance = segment_distance(point, previous, end);
                            if distance < best {
                                best = distance;
                            }
                            previous = end;
                            found_segment = true;
                        }
                        index += 3;
                    }
                    if found_segment {
                        best
                    } else {
                        self.distance_to(point)
                    }
                }
                EdgeStyle::Dashed | EdgeStyle::Polyline => self.distance_to(point),
            },
            EdgeHitDetail::OrthogonalFast => {
                let [start, elbow_first, elbow_second, end] = self.elbow();
                segment_distance(point, start, elbow_first)
                    .min(segment_distance(point, elbow_first, elbow_second))
                    .min(segment_distance(point, elbow_second, end))
            }
        }
    }

    pub(crate) fn midpoint(&self) -> Option<Point> {
        if self.samples.len() < 2 {
            return Some(Point::new(
                (self.from.x + self.to.x) / 2.0,
                (self.from.y + self.to.y) / 2.0,
            ));
        }
        let total: f32 = self
            .samples
            .windows(2)
            .map(|pair| {
                if let [start, end] = pair {
                    point_distance(*start, *end)
                } else {
                    0.0
                }
            })
            .sum();
        if !total.is_finite() || total <= 0.0 {
            return self.samples.first().copied();
        }
        let target = total * 0.5;
        let mut travelled = 0.0;
        for pair in self.samples.windows(2) {
            let [start, end] = pair else {
                continue;
            };
            let length = point_distance(*start, *end);
            if length <= 0.0 {
                continue;
            }
            if travelled + length >= target {
                let ratio = (target - travelled) / length;
                return Some(Point::new(
                    start.x + (end.x - start.x) * ratio,
                    start.y + (end.y - start.y) * ratio,
                ));
            }
            travelled += length;
        }
        self.samples.last().copied()
    }
}

fn handle_length(along: f32, across: f32) -> f32 {
    (along.abs() * HANDLE_RATIO)
        .max(MIN_HANDLE.min(along.hypot(across)))
        .min(MAX_HANDLE)
}

fn control_point(start: Point, side: PortSide, other: Point) -> Point {
    let along = other.x - start.x;
    let across = other.y - start.y;
    match side {
        PortSide::Left => Point::new(start.x - handle_length(along, across), start.y),
        PortSide::Right => Point::new(start.x + handle_length(along, across), start.y),
        PortSide::Top => Point::new(start.x, start.y - handle_length(across, along)),
        PortSide::Bottom => Point::new(start.x, start.y + handle_length(across, along)),
    }
}

#[derive(Clone, Copy)]
struct RouteFrame {
    vertical: bool,
    direction: f32,
}

impl RouteFrame {
    fn facing(ends: EdgeEnds) -> Option<RouteFrame> {
        let (vertical, direction) = match (ends.from_side, ends.to_side) {
            (PortSide::Right, PortSide::Left) => (false, 1.0),
            (PortSide::Left, PortSide::Right) => (false, -1.0),
            (PortSide::Bottom, PortSide::Top) => (true, 1.0),
            (PortSide::Top, PortSide::Bottom) => (true, -1.0),
            _ => return None,
        };
        let frame = RouteFrame {
            vertical,
            direction,
        };
        (frame.local(ends.to).x > frame.local(ends.from).x).then_some(frame)
    }

    fn local(self, point: Point) -> Point {
        if self.vertical {
            Point::new(point.y * self.direction, point.x)
        } else {
            Point::new(point.x * self.direction, point.y)
        }
    }

    fn world(self, point: Point) -> Point {
        if self.vertical {
            Point::new(point.y, point.x * self.direction)
        } else {
            Point::new(point.x * self.direction, point.y)
        }
    }

    fn local_rect(self, rect: Rect) -> Rect {
        Rect::from_corners(
            self.local(rect.origin),
            self.local(Point::new(rect.right(), rect.bottom())),
        )
    }

    fn world_rect(self, rect: Rect) -> Rect {
        Rect::from_corners(
            self.world(rect.origin),
            self.world(Point::new(rect.right(), rect.bottom())),
        )
    }
}

fn route_curve(
    ends: EdgeEnds,
    lane: u32,
    cards_in: impl Fn(Rect) -> Vec<Rect>,
) -> (Vec<Point>, Option<Rect>) {
    let plain = [
        ends.from,
        control_point(ends.from, ends.from_side, ends.to),
        control_point(ends.to, ends.to_side, ends.from),
        ends.to,
    ];
    let Some(frame) = RouteFrame::facing(ends) else {
        return (plain.to_vec(), None);
    };
    let local_plain = plain.map(|point| frame.local(point));
    let bounds = bounds_of(&local_plain);
    let search = grown_across(bounds, ROUTE_REACH);
    let mut cards = cards_in(frame.world_rect(search));
    for card in &mut cards {
        *card = frame.local_rect(*card);
    }
    let [start, .., end] = local_plain;
    let avoidable = |card: &Rect| {
        let near = card.inflate(LINE_CLEARANCE);
        !near.contains(start) && !near.contains(end)
    };
    let slope = Slope::new(local_plain);
    let mut column = (f32::NAN, f32::NAN);
    let mut levels = (0.0, 0.0);
    let blocking: Vec<(f32, f32)> = cards
        .iter()
        .filter(|card| {
            if column != (card.origin.x, card.size.width) {
                column = (card.origin.x, card.size.width);
                levels = slope.levels_beside(card, 0.0);
            }
            slope.comes_near(card, levels) && avoidable(card)
        })
        .map(|card| (card.origin.x, card.right()))
        .collect();
    if blocking.is_empty() {
        let seen = grown_across(bounds, SEEN_MARGIN);
        return (plain.to_vec(), Some(frame.world_rect(seen)));
    }
    if frame.direction < 0.0 {
        cards.reverse();
    }
    cards.sort_by(|left, right| left.origin.x.total_cmp(&right.origin.x));
    cards.retain(avoidable);
    let mut router = Router::new(&cards, search, bounds, lane);
    let points = router
        .bend(&cards, &slope, local_plain, blocking)
        .into_iter()
        .map(|point| frame.world(point))
        .collect();
    (points, Some(frame.world_rect(router.seen)))
}

fn grown_across(rect: Rect, amount: f32) -> Rect {
    Rect::from_corners(
        Point::new(rect.origin.x, rect.origin.y - amount),
        Point::new(rect.right(), rect.bottom() + amount),
    )
}

struct Slope {
    outline: [Point; MIN_SAMPLE_INTERVALS + 1],
    side_climb: f32,
}

impl Slope {
    fn new([start, control_a, control_b, end]: [Point; 4]) -> Slope {
        Slope {
            outline: std::array::from_fn(|step| {
                let t = step as f32 / MIN_SAMPLE_INTERVALS as f32;
                cubic_point(start, control_a, control_b, end, t)
            }),
            side_climb: LINE_CLEARANCE * (end.y - start.y).abs() / (end.x - control_a.x),
        }
    }

    fn level_at(&self, along: f32) -> f32 {
        let next = self.outline.partition_point(|point| point.x < along);
        let before = self.outline.get(next.saturating_sub(1));
        match (before, self.outline.get(next)) {
            (Some(start), Some(end)) if end.x > start.x => {
                start.y + (end.y - start.y) * (along - start.x) / (end.x - start.x)
            }
            (_, Some(point)) | (Some(point), None) => point.y,
            (None, None) => 0.0,
        }
    }

    fn comes_near(&self, card: &Rect, levels: (f32, f32)) -> bool {
        overlaps_levels(card, LINE_CLEARANCE, levels)
            || (self.side_climb > LINE_CLEARANCE
                && overlaps_levels(card, self.side_climb, levels)
                && overlaps_levels(card, 0.0, self.levels_beside(card, LINE_CLEARANCE)))
    }

    fn levels_beside(&self, card: &Rect, along: f32) -> (f32, f32) {
        let [first, .., last] = &self.outline;
        if card.origin.x >= last.x || card.right() <= first.x {
            return (f32::INFINITY, f32::NEG_INFINITY);
        }
        let (one, other) = if self.side_climb > 0.0 {
            (
                self.level_at((card.origin.x - along).max(first.x)),
                self.level_at((card.right() + along).min(last.x)),
            )
        } else {
            (first.y, last.y)
        };
        (one.min(other), one.max(other))
    }
}

fn overlaps_levels(card: &Rect, across: f32, (top, bottom): (f32, f32)) -> bool {
    top < card.bottom() + across && bottom > card.origin.y - across
}

#[derive(Clone, Copy)]
struct Stop {
    start: f32,
    end: f32,
    level: f32,
}

#[derive(Clone, Copy, Default)]
struct Choice {
    level: f32,
    hits: u32,
    cost: f32,
    previous: u32,
}

struct Router {
    widest: f32,
    search: Rect,
    seen: Rect,
    lane: f32,
}

impl Router {
    fn new(cards: &[Rect], search: Rect, bounds: Rect, lane: u32) -> Router {
        Router {
            widest: cards.iter().map(|card| card.size.width).fold(0.0, f32::max),
            search,
            seen: grown_across(bounds, SEEN_MARGIN),
            lane: (lane % ROUTE_LANES) as f32,
        }
    }

    fn cards_between<'a>(
        &self,
        unpassed: &mut &'a [Rect],
        start: f32,
        end: f32,
    ) -> impl Iterator<Item = &'a Rect> + use<'a> {
        while let [first, rest @ ..] = *unpassed
            && first.origin.x + self.widest <= start
        {
            *unpassed = rest;
        }
        unpassed
            .iter()
            .take_while(move |card| card.origin.x < end)
            .filter(move |card| card.right() > start)
    }

    fn bend(
        &mut self,
        cards: &[Rect],
        slope: &Slope,
        plain: [Point; 4],
        mut blocking: Vec<(f32, f32)>,
    ) -> Vec<Point> {
        let [from, .., to] = plain;
        let mut fewest = blocking.len() as u32;
        let mut best = plain.to_vec();
        let mut route: Vec<Stop> = Vec::new();
        let mut reach = NEAR_LEVEL_REACH;
        let mut visited = 0;
        while visited == 0 || visited + blocking.len() <= MAX_SPAN_VISITS {
            blocking.sort_unstable_by(|left, right| left.0.total_cmp(&right.0));
            blocking = merge_spans(&blocking, CARD_CLEARANCE * 2.0);
            visited += blocking.len();
            let Some((hits, stops)) =
                self.choose_levels(cards, from, to, &blocking, reach, |along| {
                    if route.is_empty() {
                        slope.level_at(along)
                    } else {
                        route_level(&route, along)
                    }
                })
            else {
                break;
            };
            if hits < fewest {
                fewest = hits;
                best = stop_points(&stops);
            }
            route = stops;
            if hits == 0 {
                break;
            }
            if reach < ROUTE_REACH {
                reach = ROUTE_REACH;
                continue;
            }
            let known = blocking.len();
            self.add_blocking(cards, &route, &mut blocking);
            if blocking.len() == known {
                break;
            }
        }
        best
    }

    fn add_blocking(&self, cards: &[Rect], route: &[Stop], blocking: &mut Vec<(f32, f32)>) {
        let mut unpassed = cards;
        for pair in route.windows(2) {
            let [before, after] = pair else {
                continue;
            };
            let between = self.cards_between(&mut unpassed, before.end, after.start);
            for card in cards_near(*before, *after, between) {
                let known = blocking
                    .iter()
                    .any(|(start, end)| *start <= card.origin.x && card.right() <= *end);
                if !known {
                    blocking.push((card.origin.x, card.right()));
                }
            }
        }
    }

    fn choose_levels(
        &mut self,
        cards: &[Rect],
        from: Point,
        to: Point,
        spans: &[(f32, f32)],
        reach: f32,
        wanted: impl Fn(f32) -> f32,
    ) -> Option<(u32, Vec<Stop>)> {
        let lead = CARD_CLEARANCE.min((to.x - from.x) * 0.25);
        let within = |along: f32| along.max(from.x + lead).min(to.x - lead);
        let mut columns: Vec<(f32, f32, [Choice; MAX_LEVELS], usize)> =
            Vec::with_capacity(spans.len() + 2);
        let mut source = [Choice::default(); MAX_LEVELS];
        source[0].level = from.y;
        columns.push((from.x, from.x, source, 1));
        let mut unpassed = cards;
        let mut closed = Vec::new();
        for (start, end) in spans {
            closed.clear();
            closed.extend(
                self.cards_between(&mut unpassed, *start, *end)
                    .map(closed_levels),
            );
            let (levels, count) = self.free_levels(&closed, wanted((start + end) * 0.5), reach);
            if count == 0 {
                return None;
            }
            columns.push((
                within(*start),
                within(*end),
                levels.map(level_choice),
                count,
            ));
        }
        columns.push((to.x, to.x, [level_choice(to.y); MAX_LEVELS], 1));
        let mut unpassed = cards;
        let mut between = Vec::new();
        for index in 1..columns.len() {
            let (known, open) = columns.split_at_mut(index);
            let (Some(before), Some(after)) = (known.last(), open.first_mut()) else {
                continue;
            };
            between.clear();
            between.extend(self.cards_between(&mut unpassed, before.1, after.0));
            for choice in after.2.iter_mut().take(after.3) {
                let stop = Stop {
                    start: after.0,
                    end: after.1,
                    level: choice.level,
                };
                let mut best = Choice {
                    level: stop.level,
                    hits: u32::MAX,
                    ..Choice::default()
                };
                for (previous, candidate) in before.2.iter().take(before.3).enumerate() {
                    let climb = (candidate.level - stop.level).abs();
                    let steepness = climb / (stop.start - before.1).max(1.0);
                    let cost = candidate.cost + climb * (1.0 + steepness);
                    if (candidate.hits, cost) >= (best.hits, best.cost) {
                        continue;
                    }
                    let start = Stop {
                        start: before.0,
                        end: before.1,
                        level: candidate.level,
                    };
                    let near = cards_near(start, stop, between.iter().copied()).count() as u32;
                    let hits = candidate.hits + near;
                    if (hits, cost) < (best.hits, best.cost) {
                        best.hits = hits;
                        best.cost = cost;
                        best.previous = previous as u32;
                    }
                }
                *choice = best;
            }
        }
        let hits = columns.last()?.2.first()?.hits;
        let mut stops = Vec::with_capacity(columns.len());
        let mut picked = 0;
        for (start, end, choices, _) in columns.iter().rev() {
            let choice = choices.get(picked as usize)?;
            stops.push(Stop {
                start: *start,
                end: *end,
                level: choice.level,
            });
            picked = choice.previous;
        }
        stops.reverse();
        Some((hits, stops))
    }

    fn free_levels(
        &mut self,
        closed: &[(f32, f32)],
        wanted: f32,
        reach: f32,
    ) -> ([f32; MAX_LEVELS], usize) {
        let mut levels = [0.0; MAX_LEVELS];
        let mut count = 0;
        let mut add = |level: f32| {
            if level >= self.search.origin.y
                && level <= self.search.bottom()
                && let Some(slot) = levels.get_mut(count)
            {
                *slot = level;
                count += 1;
            }
        };
        let sides = [-1.0, 1.0].map(|direction| {
            let near = leave_cards(closed, wanted, direction);
            let end = next_card(closed, near, direction).filter(|end| (end - near).abs() <= reach);
            (direction, near, end, end.unwrap_or(near + direction * reach))
        });
        let [(.., top_end, highest), (.., bottom_end, lowest)] = sides;
        let is_free = sides.iter().all(|(_, near, ..)| *near == wanted);
        let share = self.lane / (2.0 * ROUTE_LANES as f32);
        let lane_in = |gap: f32| (self.lane * LANE_STEP).min(gap * share);
        for (direction, near, end, far) in sides {
            let gap = if is_free { lowest - highest } else { (far - near).abs() };
            let lane = direction * lane_in(gap);
            if !is_free {
                add(near + lane);
            }
            if end.is_some() {
                add(far - lane);
            } else if reach > NEAR_LEVEL_REACH {
                add(far);
            }
        }
        if is_free {
            let lane = lane_in(lowest - highest);
            let first = top_end.map_or(wanted, |end| wanted.max(end + lane));
            add(bottom_end.map_or(first, |end| first.min(end - lane)));
            if reach > NEAR_LEVEL_REACH && top_end.is_some() && bottom_end.is_some() {
                add((highest + lowest) * 0.5);
            }
        }
        let top = self.search.origin.y.max(highest - SEEN_MARGIN);
        let bottom = self.search.bottom().min(lowest + SEEN_MARGIN);
        self.seen = self.seen.union(&Rect::from_corners(
            Point::new(self.seen.origin.x, top),
            Point::new(self.seen.right(), bottom),
        ));
        (levels, count)
    }
}

fn closed_levels(card: &Rect) -> (f32, f32) {
    (
        card.origin.y - CARD_CLEARANCE,
        card.bottom() + CARD_CLEARANCE,
    )
}

fn leave_cards(closed: &[(f32, f32)], mut level: f32, direction: f32) -> f32 {
    while let Some((top, bottom)) = closed
        .iter()
        .find(|(top, bottom)| *top < level && level < *bottom)
    {
        level = if direction > 0.0 { *bottom } else { *top };
    }
    level
}

fn next_card(closed: &[(f32, f32)], level: f32, direction: f32) -> Option<f32> {
    closed
        .iter()
        .map(|(top, bottom)| if direction > 0.0 { *top } else { *bottom })
        .filter(|edge| (edge - level) * direction >= 0.0)
        .min_by(|left, right| (left * direction).total_cmp(&(right * direction)))
}

fn cards_near<'a>(
    before: Stop,
    after: Stop,
    cards: impl Iterator<Item = &'a Rect>,
) -> impl Iterator<Item = &'a Rect> {
    let top = before.level.min(after.level) - LINE_CLEARANCE;
    let bottom = before.level.max(after.level) + LINE_CLEARANCE;
    let mut slope = None;
    cards.filter(move |card| {
        if card.origin.y >= bottom || card.bottom() <= top {
            return false;
        }
        let slope = slope.get_or_insert_with(|| {
            Slope::new(bent_cubic(
                Point::new(before.end, before.level),
                Point::new(after.start, after.level),
            ))
        });
        slope.comes_near(card, slope.levels_beside(card, 0.0))
    })
}

fn level_choice(level: f32) -> Choice {
    Choice {
        level,
        ..Choice::default()
    }
}

fn merge_spans(sorted: &[(f32, f32)], minimum_gap: f32) -> Vec<(f32, f32)> {
    let mut merged: Vec<(f32, f32)> = Vec::with_capacity(sorted.len());
    for (start, end) in sorted.iter().copied() {
        match merged.last_mut() {
            Some(last) if start - last.1 < minimum_gap => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

fn route_level(route: &[Stop], along: f32) -> f32 {
    let next = route.partition_point(|stop| stop.end < along);
    match (
        next.checked_sub(1).and_then(|index| route.get(index)),
        route.get(next),
    ) {
        (Some(before), Some(after)) if along < after.start => Slope::new(bent_cubic(
            Point::new(before.end, before.level),
            Point::new(after.start, after.level),
        ))
        .level_at(along),
        (_, Some(stop)) | (Some(stop), None) => stop.level,
        (None, None) => 0.0,
    }
}

fn stop_points(route: &[Stop]) -> Vec<Point> {
    let mut points = Vec::with_capacity(route.len() * 6);
    let mut cursor: Option<Point> = None;
    for stop in route {
        let start = Point::new(stop.start, stop.level);
        let end = Point::new(stop.end, stop.level);
        match cursor {
            Some(cursor) => points.extend(bent_cubic(cursor, start).into_iter().skip(1)),
            None => points.push(start),
        }
        if end.x > start.x {
            points.extend(bent_cubic(start, end).into_iter().skip(1));
        }
        cursor = Some(end);
    }
    points
}

fn bent_cubic(start: Point, end: Point) -> [Point; 4] {
    let along = end.x - start.x;
    let handle = handle_length(along, end.y - start.y).min(along);
    [
        start,
        Point::new(start.x + handle, start.y),
        Point::new(end.x - handle, end.y),
        end,
    ]
}

pub(crate) fn cubics(points: &[Point]) -> impl Iterator<Item = [Point; 4]> + '_ {
    (0..points.len().saturating_sub(1) / 3)
        .filter_map(move |index| points.get(index * 3..index * 3 + 4)?.try_into().ok())
}

pub(crate) fn cubic_pieces(cubic: [Point; 4]) -> impl Iterator<Item = [Point; 4]> {
    let count = piece_count(cubic);
    let mut rest = cubic;
    (0..count).map(move |index| {
        let remaining = count - index;
        if remaining == 1 {
            return rest;
        }
        let [start, control_a, control_b, end] = rest;
        let t = 1.0 / remaining as f32;
        let first = interpolate(start, control_a, t);
        let middle = interpolate(control_a, control_b, t);
        let last = interpolate(control_b, end, t);
        let first_middle = interpolate(first, middle, t);
        let middle_last = interpolate(middle, last, t);
        let join = interpolate(first_middle, middle_last, t);
        rest = [join, middle_last, last, end];
        [start, first, first_middle, join]
    })
}

pub(crate) fn piece_arc_length([start, control_a, control_b, end]: [Point; 4]) -> f32 {
    let mut previous = start;
    let mut length = 0.0;
    for step in 1..=PIECE_SEGMENTS {
        let t = step as f32 / PIECE_SEGMENTS as f32;
        let next = cubic_point(start, control_a, control_b, end, t);
        length += point_distance(previous, next);
        previous = next;
    }
    length
}

fn piece_count(cubic: [Point; 4]) -> usize {
    let [start, others @ ..] = cubic;
    if others.iter().all(|point| point.y == start.y) || others.iter().all(|point| point.x == start.x)
    {
        return 1;
    }
    ((control_length(cubic) / PIECE_LENGTH).ceil() as usize).clamp(1, MAX_PIECES)
}

fn control_length([start, control_a, control_b, end]: [Point; 4]) -> f32 {
    point_distance(start, control_a)
        + point_distance(control_a, control_b)
        + point_distance(control_b, end)
}

fn interpolate(start: Point, end: Point, t: f32) -> Point {
    Point::new(
        start.x + (end.x - start.x) * t,
        start.y + (end.y - start.y) * t,
    )
}

fn bezier_samples(points: &[Point]) -> Vec<Point> {
    let fewest = if points.len() > 4 {
        MIN_BENT_INTERVALS
    } else {
        MIN_SAMPLE_INTERVALS
    };
    let mut samples = Vec::with_capacity(points.len() / 3 * fewest + 1);
    samples.extend(points.first().copied());
    for cubic in cubics(points) {
        let intervals = ((control_length(cubic) / SAMPLE_LENGTH).ceil() as usize)
            .clamp(fewest, MAX_SAMPLE_INTERVALS);
        let [start, control_a, control_b, end] = cubic;
        if start.y == end.y && control_a.y == start.y && control_b.y == end.y {
            samples.push(end);
            continue;
        }
        for step in 1..=intervals {
            let t = step as f32 / intervals as f32;
            samples.push(cubic_point(start, control_a, control_b, end, t));
        }
    }
    samples
}

pub(crate) fn cubic_point(start: Point, control_a: Point, control_b: Point, end: Point, t: f32) -> Point {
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

fn elbow_points(from: Point, from_side: PortSide, to: Point) -> [Point; 4] {
    match from_side {
        PortSide::Left | PortSide::Right => {
            let middle_x = (from.x + to.x) / 2.0;
            [
                from,
                Point::new(middle_x, from.y),
                Point::new(middle_x, to.y),
                to,
            ]
        }
        PortSide::Top | PortSide::Bottom => {
            let middle_y = (from.y + to.y) / 2.0;
            [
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

    fn curve(from: Point, to: Point) -> EdgeGeometry {
        EdgeGeometry::compute(EdgeStyle::Bezier, from, PortSide::Right, to, PortSide::Left)
    }

    fn routed_between_cards(source: Rect, target: Rect, cards: &[Rect]) -> EdgeGeometry {
        routed_in_lane(source, target, cards, 0)
    }

    fn routed_in_lane(source: Rect, target: Rect, cards: &[Rect], lane: u32) -> EdgeGeometry {
        let ends = EdgeEnds {
            from: Point::new(source.right(), source.center().y),
            from_side: PortSide::Right,
            to: Point::new(target.origin.x, target.center().y),
            to_side: PortSide::Left,
        };
        EdgeGeometry::routed(
            EdgeStyle::Bezier,
            ends.attached(source, target),
            lane,
            |area| {
                cards
                    .iter()
                    .copied()
                    .filter(|card| card.intersects(&area))
                    .collect()
            },
        )
    }

    fn assert_joins_are_smooth(geometry: &EdgeGeometry) {
        let pieces: Vec<[Point; 4]> = cubics(&geometry.points).collect();
        for pair in pieces.windows(2) {
            let incoming = Point::new(pair[0][3].x - pair[0][2].x, pair[0][3].y - pair[0][2].y);
            let outgoing = Point::new(pair[1][1].x - pair[1][0].x, pair[1][1].y - pair[1][0].y);
            let lengths = incoming.x.hypot(incoming.y) * outgoing.x.hypot(outgoing.y);
            assert!(lengths > 0.0);
            let cosine = (incoming.x * outgoing.x + incoming.y * outgoing.y) / lengths;
            assert_close(cosine, 1.0, 1e-3);
        }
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
    fn handles_grow_with_the_horizontal_distance_within_bounds() {
        let handle = |dx: f32| curve(Point::default(), Point::new(dx, 300.0)).points[1].x;
        assert_close(handle(10.0), MIN_HANDLE, 1e-4);
        assert_close(handle(200.0), 100.0, 1e-4);
        assert_close(handle(-200.0), 100.0, 1e-4);
        assert_close(handle(5000.0), MAX_HANDLE, 1e-4);
    }

    #[test]
    fn curve_shape_changes_continuously_while_an_end_moves() {
        let from = Point::new(0.0, 0.0);
        let mut previous = curve(from, Point::new(-600.0, 200.0));
        for step in -599..=900 {
            let current = curve(from, Point::new(step as f32, 200.0));
            assert_eq!(current.points.len(), 4);
            for (before, after) in previous.points.iter().zip(&current.points) {
                assert!(point_distance(*before, *after) <= 2.0);
            }
            previous = current;
        }
    }

    #[test]
    fn stacked_cards_link_their_facing_sides() {
        let upper = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let lower = Rect::new(Point::new(60.0, 160.0), Size::new(200.0, 100.0));
        let down = routed_between_cards(upper, lower, &[]);
        assert_eq!(
            (down.from_side, down.to_side),
            (PortSide::Bottom, PortSide::Top)
        );
        assert_eq!(down.from, Point::new(100.0, 100.0));
        assert_eq!(down.to, Point::new(160.0, 160.0));
        let up = routed_between_cards(lower, upper, &[]);
        assert_eq!(
            (up.from_side, up.to_side),
            (PortSide::Top, PortSide::Bottom)
        );
        assert_eq!(up.from, Point::new(160.0, 160.0));
        assert_eq!(up.to, Point::new(100.0, 100.0));
        for geometry in [&down, &up] {
            assert_eq!(geometry.points.len(), 4);
            assert_eq!(geometry.points[1].x, geometry.points[0].x);
            assert_eq!(geometry.points[2].x, geometry.points[3].x);
            assert!(geometry.bounds.origin.y >= 100.0 && geometry.bounds.bottom() <= 160.0);
        }
    }

    #[test]
    fn cards_overlapping_less_than_half_keep_their_ports() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let target = Rect::new(Point::new(101.0, 160.0), Size::new(200.0, 100.0));
        let geometry = routed_between_cards(source, target, &[]);
        assert_eq!(
            (geometry.from_side, geometry.to_side),
            (PortSide::Right, PortSide::Left)
        );
        assert_eq!(geometry.from, Point::new(200.0, 50.0));
        assert_eq!(geometry.to, Point::new(101.0, 210.0));
    }

    #[test]
    fn blocked_column_link_passes_beside_the_middle_card() {
        let upper = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let middle = Rect::new(Point::new(0.0, 160.0), Size::new(200.0, 100.0));
        let lower = Rect::new(Point::new(0.0, 320.0), Size::new(200.0, 100.0));
        let neighbor = Rect::new(Point::new(-210.0, 160.0), Size::new(200.0, 100.0));
        for (source, target) in [(upper, lower), (lower, upper)] {
            let geometry = routed_between_cards(source, target, &[middle, neighbor]);
            for card in [upper, middle, lower, neighbor] {
                assert_eq!(inner_samples(&geometry, card), 0);
            }
            assert!(geometry.bounds.right() > middle.right());
            assert_joins_are_smooth(&geometry);
        }
    }

    #[test]
    fn backward_link_uses_the_facing_sides_at_port_height() {
        let source = Rect::new(Point::new(600.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(0.0, 200.0), Size::new(100.0, 80.0));
        let geometry = routed_between_cards(source, target, &[]);
        assert_eq!(
            (geometry.from_side, geometry.to_side),
            (PortSide::Left, PortSide::Right)
        );
        assert_eq!(geometry.from, Point::new(600.0, 25.0));
        assert_eq!(geometry.to, Point::new(100.0, 240.0));
        assert_eq!(geometry.points[1].y, 25.0);
        assert_eq!(geometry.points[2].y, 240.0);
        assert_eq!(geometry.bounds.origin.x, 100.0);
        assert_eq!(geometry.bounds.right(), 600.0);
    }

    #[test]
    fn unobstructed_curve_ignores_cards_it_does_not_cross() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
        let target = Rect::new(Point::new(600.0, 400.0), Size::new(100.0, 50.0));
        let corner = Rect::new(Point::new(450.0, 40.0), Size::new(100.0, 50.0));
        let geometry = routed_between_cards(source, target, &[corner]);
        assert_eq!(geometry.points.len(), 4);
        assert_eq!(
            geometry.obstacle_area,
            Some(grown_across(geometry.bounds, SEEN_MARGIN))
        );
    }

    #[test]
    fn blocked_curve_uses_the_gap_between_two_rows() {
        let source = Rect::new(Point::new(0.0, 100.0), Size::new(100.0, 80.0));
        let target = Rect::new(Point::new(900.0, 100.0), Size::new(100.0, 80.0));
        let cards = [
            Rect::new(Point::new(300.0, -640.0), Size::new(200.0, 800.0)),
            Rect::new(Point::new(320.0, 200.0), Size::new(200.0, 400.0)),
            Rect::new(Point::new(650.0, 150.0), Size::new(100.0, 200.0)),
        ];
        let geometry = routed_between_cards(source, target, &cards);
        assert!(geometry.points.len() > 4);
        for card in cards {
            assert_eq!(inner_samples(&geometry, card), 0);
        }
        assert!(geometry.bounds.origin.y > 60.0);
        assert!(geometry.bounds.bottom() < 200.0);
        assert_joins_are_smooth(&geometry);
    }

    fn runs(geometry: &EdgeGeometry) -> Vec<(f32, f32, f32)> {
        cubics(&geometry.points)
            .filter(|[start, .., end]| start.y == end.y)
            .map(|[start, .., end]| (start.x, end.x, start.y))
            .collect()
    }

    #[test]
    fn one_run_moves_inside_its_gap_before_a_second_run_is_added() {
        let source = Rect::new(Point::new(-1256.0, 1086.0), Size::new(280.0, 73.0));
        let target = Rect::new(Point::new(0.0, 69.0), Size::new(280.0, 71.0));
        let mood = Rect::new(Point::new(-816.0, 334.0), Size::new(280.0, 71.0));
        let upper = Rect::new(Point::new(-440.0, 167.0), Size::new(280.0, 71.0));
        let lower = Rect::new(Point::new(-440.0, 597.0), Size::new(280.0, 71.0));
        let geometry = routed_between_cards(source, target, &[mood, upper, lower]);
        let runs = runs(&geometry);
        assert_eq!(runs.len(), 1);
        let (start, end, level) = runs[0];
        assert_eq!((start, end), (-440.0, -160.0));
        assert!(level > 250.0 && level < 585.0);
        for card in [mood, upper, lower] {
            assert_eq!(inner_samples(&geometry, card.inflate(LINE_CLEARANCE)), 0);
        }
        assert_joins_are_smooth(&geometry);
    }

    #[test]
    fn a_second_run_hugs_the_card_that_blocks_it() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 60.0));
        let target = Rect::new(Point::new(1100.0, 0.0), Size::new(100.0, 60.0));
        let first = Rect::new(Point::new(250.0, -640.0), Size::new(250.0, 680.0));
        let second = Rect::new(Point::new(650.0, 45.0), Size::new(250.0, 700.0));
        let geometry = routed_between_cards(source, target, &[first, second]);
        assert_eq!(
            runs(&geometry),
            vec![(250.0, 500.0, 52.0), (650.0, 900.0, 33.0)]
        );
        assert_joins_are_smooth(&geometry);
    }

    #[test]
    fn a_line_does_not_run_along_the_edge_of_a_card() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 60.0));
        let target = Rect::new(Point::new(900.0, 0.0), Size::new(100.0, 60.0));
        for (top, bent) in [(30.0, true), (35.0, true), (37.0, false)] {
            let card = Rect::new(Point::new(300.0, top), Size::new(300.0, 80.0));
            let geometry = routed_between_cards(source, target, &[card]);
            assert_eq!(geometry.points.len() > 4, bent);
            assert_eq!(inner_samples(&geometry, card.inflate(LINE_CLEARANCE)), 0);
        }
    }

    #[test]
    fn lines_from_different_lanes_share_a_gap_without_touching() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 60.0));
        let target = Rect::new(Point::new(900.0, 0.0), Size::new(100.0, 60.0));
        let level = |cards: &[Rect], lane: u32| {
            let geometry = routed_in_lane(source, target, cards, lane);
            for card in cards {
                assert_eq!(inner_samples(&geometry, card.inflate(LINE_CLEARANCE)), 0);
            }
            runs(&geometry)[0].2
        };
        let card = Rect::new(Point::new(300.0, 0.0), Size::new(300.0, 50.0));
        let open: Vec<f32> = (0..ROUTE_LANES).map(|lane| level(&[card], lane)).collect();
        assert_eq!(open, vec![62.0, 68.0, 74.0, 80.0]);
        let below = Rect::new(Point::new(300.0, 90.0), Size::new(300.0, 900.0));
        let narrow: Vec<f32> = (0..ROUTE_LANES)
            .map(|lane| level(&[card, below], lane))
            .collect();
        assert!(narrow.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(narrow.iter().all(|level| (62.0..=78.0).contains(level)));
    }

    #[test]
    fn a_dragged_card_moves_the_line_without_jumps() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 60.0));
        let target = Rect::new(Point::new(900.0, 200.0), Size::new(100.0, 60.0));
        let wall = Rect::new(Point::new(620.0, 60.0), Size::new(200.0, 80.0));
        for lane in 0..ROUTE_LANES {
            let mut jumps = 0;
            let mut previous: Option<EdgeGeometry> = None;
            for step in 0..600 {
                let card = Rect::new(
                    Point::new(300.0, -250.0 + step as f32),
                    Size::new(200.0, 80.0),
                );
                let geometry = routed_in_lane(source, target, &[card, wall], lane);
                assert_eq!(inner_samples(&geometry, card), 0);
                if let Some(previous) = previous {
                    let moved = (0..=80).map(|column| {
                        let along = 100.0 + column as f32 * 10.0;
                        let level = |geometry: &EdgeGeometry| {
                            geometry
                                .samples
                                .windows(2)
                                .find(|pair| along <= pair[1].x)
                                .map_or(230.0, |pair| {
                                    let share = (along - pair[0].x) / (pair[1].x - pair[0].x);
                                    pair[0].y + (pair[1].y - pair[0].y) * share
                                })
                        };
                        (level(&previous) - level(&geometry)).abs()
                    });
                    jumps += usize::from(moved.fold(0.0, f32::max) > 4.0);
                }
                previous = Some(geometry);
            }
            assert!(jumps <= 4, "{jumps} jumps in lane {lane}");
        }
    }

    #[test]
    fn a_card_over_an_endpoint_does_not_bend_the_line() {
        let source = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 60.0));
        let target = Rect::new(Point::new(600.0, 0.0), Size::new(100.0, 60.0));
        let cover = Rect::new(Point::new(40.0, 10.0), Size::new(120.0, 60.0));
        let geometry = routed_between_cards(source, target, &[cover]);
        assert_eq!(geometry.points.len(), 4);
    }

    #[test]
    fn curve_without_a_free_gap_stays_plain() {
        let source = Rect::new(Point::new(0.0, 100.0), Size::new(100.0, 80.0));
        let target = Rect::new(Point::new(600.0, 100.0), Size::new(100.0, 80.0));
        let wall = Rect::new(Point::new(300.0, -5000.0), Size::new(100.0, 10000.0));
        let geometry = routed_between_cards(source, target, &[wall]);
        assert_eq!(geometry.points.len(), 4);
    }

    #[test]
    fn endpoint_offsets_stay_near_the_port_and_on_the_card() {
        let rect = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let offsets = |anchor: Point, count: usize| -> Vec<f32> {
            (0..count)
                .map(|position| endpoint_offset(anchor, PortSide::Right, rect, position, count))
                .collect()
        };
        assert_eq!(offsets(Point::new(200.0, 50.0), 1), vec![0.0]);
        assert_eq!(offsets(Point::new(200.0, 50.0), 3), vec![-4.0, 0.0, 4.0]);
        assert_eq!(offsets(Point::new(200.0, 0.0), 3), vec![0.0, 4.0, 8.0]);
        let crowded = offsets(Point::new(200.0, 100.0), 30);
        assert!(crowded.windows(2).all(|pair| pair[0] < pair[1]));
        assert_close(crowded[0], -MAX_ENDPOINT_SPREAD, 1e-3);
        assert_close(crowded[29], 0.0, 1e-3);
    }

    #[test]
    fn backward_ends_keep_away_from_forward_ends_on_the_card() {
        let rect = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 70.0));
        let shift = |anchor: f32, after: bool| {
            backward_shift(
                Point::new(0.0, anchor),
                PortSide::Left,
                rect,
                (-2.0, 2.0),
                (0.0, 0.0),
                after,
            )
        };
        assert_eq!(shift(32.0, true), 18.0);
        assert_eq!(shift(32.0, false), -18.0);
        assert_eq!(shift(60.0, true), -18.0);
        assert_eq!(shift(10.0, false), 18.0);
        let crowded = |after: bool| {
            backward_shift(
                Point::new(0.0, 25.0),
                PortSide::Left,
                rect,
                (-12.0, 12.0),
                (-12.0, 12.0),
                after,
            )
        };
        assert_eq!(crowded(true), 33.0);
        assert_eq!(crowded(false), 33.0);
    }

    #[test]
    fn cubic_pieces_follow_the_curve_and_stay_bounded() {
        for length in [1.0, 200.0, 900.0, 1.0e7] {
            let cubic = [
                Point::new(0.0, 0.0),
                Point::new(length * 0.5, 0.0),
                Point::new(length * 0.5, length * 0.3),
                Point::new(length, length * 0.3),
            ];
            let pieces: Vec<[Point; 4]> = cubic_pieces(cubic).collect();
            assert!((1..=MAX_PIECES).contains(&pieces.len()));
            assert_eq!(pieces[0][0], cubic[0]);
            assert_eq!(pieces[pieces.len() - 1][3], cubic[3]);
            for pair in pieces.windows(2) {
                assert_eq!(pair[0][3], pair[1][0]);
            }
            for (index, piece) in pieces.iter().enumerate() {
                let [start, control_a, control_b, end] = *piece;
                let actual = cubic_point(start, control_a, control_b, end, 0.5);
                let t = (index as f32 + 0.5) / pieces.len() as f32;
                let expected = cubic_point(cubic[0], cubic[1], cubic[2], cubic[3], t);
                assert!(point_distance(actual, expected) <= length * 1e-4);
            }
        }
        let short = [0.0, 40.0, 60.0, 100.0].map(|x| Point::new(x, 0.0));
        assert_eq!(cubic_pieces(short).count(), 1);
        let level = [0.0, 240.0, 1760.0, 2000.0].map(|x| Point::new(x, 7.0));
        assert_eq!(cubic_pieces(level).collect::<Vec<_>>(), vec![level]);
    }

    #[test]
    fn fast_hit_detail_follows_the_vertical_elbow() {
        let geometry = EdgeGeometry::compute(
            EdgeStyle::Bezier,
            Point::new(0.0, 0.0),
            PortSide::Bottom,
            Point::new(80.0, 100.0),
            PortSide::Top,
        );
        let distance = |x, y| {
            geometry.distance_to_with_detail(Point::new(x, y), EdgeHitDetail::OrthogonalFast)
        };
        assert_close(distance(40.0, 50.0), 0.0, 1e-4);
        assert_close(distance(0.0, 25.0), 0.0, 1e-4);
        assert!(distance(40.0, 0.0) > 30.0);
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

    #[test]
    fn midpoint_follows_arc_length_for_bezier_and_polyline() {
        let bezier = EdgeGeometry::compute(
            EdgeStyle::Bezier,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(100.0, 100.0),
            PortSide::Left,
        );
        let bezier_midpoint = bezier.midpoint().expect("bezier midpoint");
        assert_close(bezier_midpoint.x, 50.0, 1e-3);
        assert_close(bezier_midpoint.y, 50.0, 1e-3);

        let polyline = EdgeGeometry::compute(
            EdgeStyle::Polyline,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(100.0, 60.0),
            PortSide::Left,
        );
        let polyline_midpoint = polyline.midpoint().expect("polyline midpoint");
        assert_close(polyline_midpoint.x, 50.0, 1e-4);
        assert_close(polyline_midpoint.y, 30.0, 1e-4);
    }

    #[test]
    fn midpoint_uses_arc_length_not_endpoint_average_or_sample_index() {
        let geometry = EdgeGeometry {
            style: EdgeStyle::Bezier,
            from: Point::new(0.0, 0.0),
            from_side: PortSide::Right,
            to: Point::new(100.0, 10.0),
            to_side: PortSide::Left,
            points: Vec::new(),
            samples: vec![
                Point::new(0.0, 0.0),
                Point::new(20.0, 0.0),
                Point::new(20.0, 0.0),
                Point::new(20.0, 10.0),
                Point::new(100.0, 10.0),
            ]
            .into(),
            bounds: Rect::from_corners(Point::new(0.0, 0.0), Point::new(100.0, 10.0)),
            obstacle_area: None,
        };
        let midpoint = geometry.midpoint().expect("midpoint");
        assert_close(midpoint.x, 45.0, 1e-4);
        assert_close(midpoint.y, 10.0, 1e-4);
    }

    #[test]
    fn midpoint_falls_back_to_endpoint_average_without_samples() {
        let geometry = EdgeGeometry {
            style: EdgeStyle::Polyline,
            from: Point::new(10.0, 20.0),
            from_side: PortSide::Right,
            to: Point::new(30.0, 60.0),
            to_side: PortSide::Left,
            points: Vec::new(),
            samples: Vec::new().into(),
            bounds: Rect::default(),
            obstacle_area: None,
        };
        let midpoint = geometry.midpoint().expect("fallback midpoint");
        assert_close(midpoint.x, 20.0, 1e-4);
        assert_close(midpoint.y, 40.0, 1e-4);

        let single = EdgeGeometry {
            samples: vec![Point::new(1.0, 2.0)].into(),
            ..geometry
        };
        let single_midpoint = single.midpoint().expect("single sample midpoint");
        assert_close(single_midpoint.x, 20.0, 1e-4);
        assert_close(single_midpoint.y, 40.0, 1e-4);
    }

    #[test]
    fn midpoint_handles_zero_length_samples_without_nan() {
        let zero_length = EdgeGeometry {
            style: EdgeStyle::Polyline,
            from: Point::new(5.0, 6.0),
            from_side: PortSide::Right,
            to: Point::new(5.0, 6.0),
            to_side: PortSide::Left,
            points: Vec::new(),
            samples: vec![Point::new(5.0, 6.0), Point::new(5.0, 6.0)].into(),
            bounds: Rect::default(),
            obstacle_area: None,
        };
        let midpoint = zero_length.midpoint().expect("zero length midpoint");
        assert_eq!(midpoint, Point::new(5.0, 6.0));
        assert!(midpoint.x.is_finite() && midpoint.y.is_finite());
    }
}
