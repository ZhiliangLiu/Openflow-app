use std::collections::HashMap;
use std::hash::Hash;

use crate::contracts::{NodeId, Point, PortRef, PortSide, Rect};

const RTREE_MAX_ENTRIES: usize = 16;
const PORT_CELL_SIZE: f32 = 32.0;
const PORT_QUERY_MAX_RADIUS: f32 = 1024.0;

#[derive(Clone, Debug)]
struct IndexEntry<K> {
    key: K,
    rect: Rect,
    order: u32,
    sequence: u64,
}

#[derive(Clone, Debug)]
struct BranchChild<K> {
    bounds: Rect,
    node: Box<RTreeNode<K>>,
}

#[derive(Clone, Debug)]
enum RTreeNode<K> {
    Leaf(Vec<IndexEntry<K>>),
    Branch(Vec<BranchChild<K>>),
}

impl<K: Clone + Eq> RTreeNode<K> {
    fn bounds(&self) -> Option<Rect> {
        match self {
            Self::Leaf(entries) => entries_bounds(entries),
            Self::Branch(children) => children_bounds(children),
        }
    }

    fn insert(&mut self, entry: IndexEntry<K>) -> Option<RTreeNode<K>> {
        match self {
            Self::Leaf(entries) => {
                entries.push(entry);
                if entries.len() <= RTREE_MAX_ENTRIES {
                    return None;
                }
                let split_at = entries.len() / 2;
                let total = entries_bounds(entries).unwrap_or_default();
                let split_x = total.size.width >= total.size.height;
                entries.sort_by(|left, right| {
                    let left_center = if split_x {
                        left.rect.origin.x + left.rect.size.width * 0.5
                    } else {
                        left.rect.origin.y + left.rect.size.height * 0.5
                    };
                    let right_center = if split_x {
                        right.rect.origin.x + right.rect.size.width * 0.5
                    } else {
                        right.rect.origin.y + right.rect.size.height * 0.5
                    };
                    left_center.total_cmp(&right_center)
                });
                let right_entries = entries.split_off(split_at);
                Some(Self::Leaf(right_entries))
            }
            Self::Branch(children) => {
                let mut best_index = 0usize;
                let mut best_enlargement = f32::INFINITY;
                let mut best_area = f32::INFINITY;
                for (index, child) in children.iter().enumerate() {
                    let existing_area = rect_area(child.bounds);
                    let enlarged_area = rect_area(child.bounds.union(&entry.rect));
                    let enlargement = enlarged_area - existing_area;
                    if enlargement < best_enlargement
                        || (enlargement == best_enlargement && existing_area < best_area)
                    {
                        best_index = index;
                        best_enlargement = enlargement;
                        best_area = existing_area;
                    }
                }
                let split = if let Some(child) = children.get_mut(best_index) {
                    child.bounds = child.bounds.union(&entry.rect);
                    child.node.insert(entry)
                } else {
                    None
                };
                if let Some(sibling) = split {
                    if let Some(child) = children.get_mut(best_index)
                        && let Some(bounds) = child.node.bounds()
                    {
                        child.bounds = bounds;
                    }
                    let sibling_bounds = sibling.bounds().unwrap_or_default();
                    children.push(BranchChild {
                        bounds: sibling_bounds,
                        node: Box::new(sibling),
                    });
                }
                if children.len() <= RTREE_MAX_ENTRIES {
                    return None;
                }
                let split_at = children.len() / 2;
                let total = children_bounds(children).unwrap_or_default();
                let split_x = total.size.width >= total.size.height;
                children.sort_by(|left, right| {
                    let left_center = if split_x {
                        left.bounds.origin.x + left.bounds.size.width * 0.5
                    } else {
                        left.bounds.origin.y + left.bounds.size.height * 0.5
                    };
                    let right_center = if split_x {
                        right.bounds.origin.x + right.bounds.size.width * 0.5
                    } else {
                        right.bounds.origin.y + right.bounds.size.height * 0.5
                    };
                    left_center.total_cmp(&right_center)
                });
                let right_children = children.split_off(split_at);
                Some(Self::Branch(right_children))
            }
        }
    }

    fn remove(&mut self, key: &K, rect: Rect) -> bool {
        match self {
            Self::Leaf(entries) => {
                let before = entries.len();
                entries.retain(|entry| entry.key != *key);
                entries.len() != before
            }
            Self::Branch(children) => {
                let mut removed_index = None;
                for (index, child) in children.iter_mut().enumerate() {
                    if !child.bounds.intersects(&rect) {
                        continue;
                    }
                    if child.node.remove(key, rect) {
                        removed_index = Some(index);
                        break;
                    }
                }
                let Some(index) = removed_index else {
                    return false;
                };
                let is_empty = children
                    .get(index)
                    .is_some_and(|child| child.node.is_empty());
                if is_empty {
                    children.remove(index);
                } else if let Some(child) = children.get_mut(index)
                    && let Some(bounds) = child.node.bounds()
                {
                    child.bounds = bounds;
                }
                true
            }
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Leaf(entries) => entries.is_empty(),
            Self::Branch(children) => children.is_empty(),
        }
    }

    fn query_rect<'a>(&'a self, area: Rect, out: &mut Vec<&'a IndexEntry<K>>) {
        match self {
            Self::Leaf(entries) => {
                for entry in entries {
                    if entry.rect.intersects(&area) {
                        out.push(entry);
                    }
                }
            }
            Self::Branch(children) => {
                for child in children {
                    if child.bounds.intersects(&area) {
                        child.node.query_rect(area, out);
                    }
                }
            }
        }
    }

    fn query_point<'a>(&'a self, point: Point, out: &mut Vec<&'a IndexEntry<K>>) {
        match self {
            Self::Leaf(entries) => {
                for entry in entries {
                    if entry.rect.contains(point) {
                        out.push(entry);
                    }
                }
            }
            Self::Branch(children) => {
                for child in children {
                    if child.bounds.contains(point) {
                        child.node.query_point(point, out);
                    }
                }
            }
        }
    }
}

fn rect_area(rect: Rect) -> f32 {
    rect.size.width.max(0.0) * rect.size.height.max(0.0)
}

fn entries_bounds<K>(entries: &[IndexEntry<K>]) -> Option<Rect> {
    let mut iterator = entries.iter();
    let first = iterator.next()?;
    let mut bounds = first.rect;
    for entry in iterator {
        bounds = bounds.union(&entry.rect);
    }
    Some(bounds)
}

fn children_bounds<K>(children: &[BranchChild<K>]) -> Option<Rect> {
    let mut iterator = children.iter();
    let first = iterator.next()?;
    let mut bounds = first.bounds;
    for child in iterator {
        bounds = bounds.union(&child.bounds);
    }
    Some(bounds)
}

pub(crate) struct SpatialIndex<K> {
    root: RTreeNode<K>,
    items: HashMap<K, IndexEntry<K>>,
    next_sequence: u64,
}

impl<K> Default for SpatialIndex<K> {
    fn default() -> Self {
        Self {
            root: RTreeNode::Leaf(Vec::new()),
            items: HashMap::new(),
            next_sequence: 0,
        }
    }
}

impl<K: Clone + Eq + Hash> SpatialIndex<K> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn insert(&mut self, key: K, rect: Rect, order: u32) {
        self.remove(&key);
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        self.place(IndexEntry {
            key,
            rect,
            order,
            sequence,
        });
    }

    pub(crate) fn update(&mut self, key: &K, rect: Rect, order: u32) {
        let sequence = match self.items.get(key) {
            Some(entry) => entry.sequence,
            None => {
                let sequence = self.next_sequence;
                self.next_sequence += 1;
                sequence
            }
        };
        self.remove(key);
        self.place(IndexEntry {
            key: key.clone(),
            rect,
            order,
            sequence,
        });
    }

    pub(crate) fn remove(&mut self, key: &K) {
        let Some(entry) = self.items.remove(key) else {
            return;
        };
        self.root.remove(key, entry.rect);
        if let RTreeNode::Branch(children) = &mut self.root
            && children.len() == 1
            && let Some(only) = children.pop()
        {
            self.root = *only.node;
        }
    }

    pub(crate) fn query(&self, area: Rect) -> Vec<K> {
        let mut found = Vec::new();
        self.root.query_rect(area, &mut found);
        found.sort_by_key(|entry| (entry.order, entry.sequence));
        found.into_iter().map(|entry| entry.key.clone()).collect()
    }

    pub(crate) fn query_unordered(&self, area: Rect) -> Vec<K> {
        let mut found = Vec::new();
        self.root.query_rect(area, &mut found);
        found.into_iter().map(|entry| entry.key.clone()).collect()
    }

    pub(crate) fn entries_in(&self, area: Rect) -> impl Iterator<Item = (&K, Rect)> {
        let mut found = Vec::new();
        self.root.query_rect(area, &mut found);
        found.into_iter().map(|entry| (&entry.key, entry.rect))
    }

    pub(crate) fn root_bounds(&self) -> Option<Rect> {
        self.root.bounds()
    }

    pub(crate) fn query_point(&self, point: Point) -> Vec<K> {
        let mut found = Vec::new();
        self.root.query_point(point, &mut found);
        found.sort_by_key(|entry| (entry.order, entry.sequence));
        found.into_iter().map(|entry| entry.key.clone()).collect()
    }

    pub(crate) fn rect(&self, key: &K) -> Option<Rect> {
        self.items.get(key).map(|entry| entry.rect)
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    fn place(&mut self, entry: IndexEntry<K>) {
        self.items.insert(entry.key.clone(), entry.clone());
        if let Some(sibling) = self.root.insert(entry) {
            let old_root = std::mem::replace(&mut self.root, RTreeNode::Leaf(Vec::new()));
            let left_bounds = old_root.bounds().unwrap_or_default();
            let right_bounds = sibling.bounds().unwrap_or_default();
            self.root = RTreeNode::Branch(vec![
                BranchChild {
                    bounds: left_bounds,
                    node: Box::new(old_root),
                },
                BranchChild {
                    bounds: right_bounds,
                    node: Box::new(sibling),
                },
            ]);
        }
    }
}

#[derive(Clone, Debug)]
struct PortEntry {
    port: PortRef,
    position: Point,
    side: PortSide,
    order: (u32, u32),
}

#[derive(Default)]
pub(crate) struct PortGrid {
    cells: HashMap<(i32, i32), Vec<PortEntry>>,
    nodes: HashMap<NodeId, Vec<PortEntry>>,
}

impl PortGrid {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn set_node_ports(
        &mut self,
        node: &NodeId,
        ports: Vec<(PortRef, Point, PortSide, (u32, u32))>,
    ) {
        self.remove_node(node);
        let entries: Vec<PortEntry> = ports
            .into_iter()
            .map(|(port, position, side, order)| PortEntry {
                port,
                position,
                side,
                order,
            })
            .collect();
        for entry in &entries {
            let cell = point_cell(entry.position, PORT_CELL_SIZE);
            self.cells.entry(cell).or_default().push(entry.clone());
        }
        self.nodes.insert(node.clone(), entries);
    }

    pub(crate) fn remove_node(&mut self, node: &NodeId) {
        let Some(entries) = self.nodes.remove(node) else {
            return;
        };
        for entry in entries {
            let cell = point_cell(entry.position, PORT_CELL_SIZE);
            let mut empty = false;
            if let Some(bucket) = self.cells.get_mut(&cell) {
                bucket.retain(|candidate| candidate.port.node != *node);
                empty = bucket.is_empty();
            }
            if empty {
                self.cells.remove(&cell);
            }
        }
    }

    pub(crate) fn nearest(
        &self,
        point: Point,
        radius: f32,
        exclude: Option<&PortRef>,
    ) -> Option<PortHit> {
        self.nearest_if(point, radius, exclude, |_| true)
    }

    pub(crate) fn nearest_if(
        &self,
        point: Point,
        radius: f32,
        exclude: Option<&PortRef>,
        predicate: impl Fn(&PortRef) -> bool,
    ) -> Option<PortHit> {
        if !point.x.is_finite() || !point.y.is_finite() || !radius.is_finite() || radius < 0.0 {
            return None;
        }
        let radius = radius.min(PORT_QUERY_MAX_RADIUS);
        let (min_x, max_x) = cell_range(point.x - radius, point.x + radius, PORT_CELL_SIZE);
        let (min_y, max_y) = cell_range(point.y - radius, point.y + radius, PORT_CELL_SIZE);
        let radius_squared = radius * radius;
        let mut best: Option<(&PortEntry, f32)> = None;
        for cell_x in min_x..=max_x {
            for cell_y in min_y..=max_y {
                let Some(bucket) = self.cells.get(&(cell_x, cell_y)) else {
                    continue;
                };
                for entry in bucket {
                    if let Some(excluded) = exclude
                        && excluded == &entry.port
                    {
                        continue;
                    }
                    if !predicate(&entry.port) {
                        continue;
                    }
                    let dx = entry.position.x - point.x;
                    let dy = entry.position.y - point.y;
                    let distance = dx * dx + dy * dy;
                    if !distance.is_finite() || distance > radius_squared {
                        continue;
                    }
                    let better = match best {
                        None => true,
                        Some((current, current_distance)) => {
                            distance < current_distance
                                || (distance == current_distance && entry.order < current.order)
                        }
                    };
                    if better {
                        best = Some((entry, distance));
                    }
                }
            }
        }
        best.map(|(entry, _)| PortHit {
            port: entry.port.clone(),
            position: entry.position,
            side: entry.side,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PortHit {
    pub(crate) port: PortRef,
    pub(crate) position: Point,
    pub(crate) side: PortSide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarqueeRule {
    Partial,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the containment rule is exercised by spatial tests and has no production mode yet"
        )
    )]
    Contain,
}

pub(crate) fn marquee_selects(node: Rect, marquee: Rect, rule: MarqueeRule) -> bool {
    match rule {
        MarqueeRule::Partial => marquee.intersection_area(&node) > 0.0,
        MarqueeRule::Contain => marquee.contains_rect(&node),
    }
}

fn cell_coordinate(value: f32, size: f32) -> i32 {
    let scaled = (value / size).floor();
    scaled.clamp(i32::MIN as f32, i32::MAX as f32) as i32
}

fn cell_range(min: f32, max: f32, size: f32) -> (i32, i32) {
    (cell_coordinate(min, size), cell_coordinate(max, size))
}

fn point_cell(point: Point, size: f32) -> (i32, i32) {
    (
        cell_coordinate(point.x, size),
        cell_coordinate(point.y, size),
    )
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::time::Instant;

    use super::*;
    use crate::contracts::{PortId, Size};

    type TestPort = (PortRef, Point, PortSide, (u32, u32));

    struct Rng(u64);

    impl Rng {
        fn new(seed: u64) -> Self {
            Self(seed)
        }

        fn next_u64(&mut self) -> u64 {
            let mut value = self.0;
            value ^= value << 13;
            value ^= value >> 7;
            value ^= value << 17;
            self.0 = value;
            value
        }

        fn unit(&mut self) -> f32 {
            (self.next_u64() >> 40) as f32 / 16_777_216.0
        }

        fn range(&mut self, min: f32, max: f32) -> f32 {
            min + self.unit() * (max - min)
        }

        fn index(&mut self, len: usize) -> usize {
            (self.next_u64() % len as u64) as usize
        }
    }

    fn random_rect(rng: &mut Rng, oversized: bool) -> Rect {
        let (min, max) = if oversized {
            (2800.0, 4000.0)
        } else {
            (1.0, 200.0)
        };
        Rect::new(
            Point::new(rng.range(-2000.0, 5000.0), rng.range(-2000.0, 5000.0)),
            Size::new(rng.range(min, max), rng.range(min, max)),
        )
    }

    fn assert_queries_match(
        index: &SpatialIndex<usize>,
        items: &[Option<(Rect, u32, u64)>],
        rng: &mut Rng,
    ) {
        for _ in 0..200 {
            let area = random_rect(rng, false);
            let mut expected: Vec<usize> = items
                .iter()
                .enumerate()
                .filter_map(|(key, item)| {
                    item.as_ref()
                        .filter(|(rect, _, _)| rect.intersects(&area))
                        .map(|_| key)
                })
                .collect();
            expected.sort_by_key(|key| match items[*key] {
                Some((_, order, sequence)) => (order, sequence),
                None => (u32::MAX, u64::MAX),
            });
            assert_eq!(index.query(area), expected);
        }
    }

    fn brute_nearest(
        ports: &[TestPort],
        point: Point,
        radius: f32,
        exclude: Option<&PortRef>,
    ) -> Option<PortHit> {
        let radius_squared = radius * radius;
        let mut best: Option<(&TestPort, f32)> = None;
        for entry in ports {
            if let Some(excluded) = exclude
                && excluded == &entry.0
            {
                continue;
            }
            let dx = entry.1.x - point.x;
            let dy = entry.1.y - point.y;
            let distance = dx * dx + dy * dy;
            if distance > radius_squared {
                continue;
            }
            let better = match best {
                None => true,
                Some((current, current_distance)) => {
                    distance < current_distance
                        || (distance == current_distance && entry.3 < current.3)
                }
            };
            if better {
                best = Some((entry, distance));
            }
        }
        best.map(|(entry, _)| PortHit {
            port: entry.0.clone(),
            position: entry.1,
            side: entry.2,
        })
    }

    fn quantize(value: f32) -> f32 {
        (value / 4.0).floor() * 4.0
    }

    #[test]
    fn spatial_query_matches_brute_force() {
        let mut rng = Rng::new(0x9e37_79b9_7f4a_7c15);
        let mut index = SpatialIndex::new();
        let mut items: Vec<Option<(Rect, u32, u64)>> = Vec::new();
        for key in 0..2000 {
            let rect = random_rect(&mut rng, key < 50);
            let order = key as u32 % 50;
            let sequence = key as u64;
            index.insert(key, rect, order);
            items.push(Some((rect, order, sequence)));
        }
        for _ in 0..500 {
            let area = random_rect(&mut rng, false);
            let mut expected: Vec<usize> = items
                .iter()
                .enumerate()
                .filter_map(|(key, item)| {
                    item.as_ref()
                        .filter(|(rect, _, _)| rect.intersects(&area))
                        .map(|_| key)
                })
                .collect();
            expected.sort_by_key(|key| match items[*key] {
                Some((_, order, sequence)) => (order, sequence),
                None => (u32::MAX, u64::MAX),
            });
            assert_eq!(index.query(area), expected);
        }
    }

    #[test]
    fn spatial_update_and_remove_keep_results_consistent() {
        let mut rng = Rng::new(0x2545_f491_4f6c_dd1d);
        let mut index = SpatialIndex::new();
        let mut items: Vec<Option<(Rect, u32, u64)>> = Vec::new();
        for key in 0..500 {
            let rect = random_rect(&mut rng, key % 20 == 0);
            let order = rng.next_u64() as u32 % 1000;
            let sequence = key as u64;
            index.insert(key, rect, order);
            items.push(Some((rect, order, sequence)));
        }
        for _ in 0..500 {
            let key = rng.index(items.len());
            let Some((_, _, sequence)) = items[key] else {
                continue;
            };
            if rng.next_u64().is_multiple_of(2) {
                index.remove(&key);
                items[key] = None;
            } else {
                let rect = random_rect(&mut rng, false);
                let order = rng.next_u64() as u32 % 1000;
                index.update(&key, rect, order);
                items[key] = Some((rect, order, sequence));
            }
        }
        assert_eq!(
            index.len(),
            items.iter().filter(|item| item.is_some()).count()
        );
        assert_queries_match(&index, &items, &mut rng);
    }

    #[test]
    fn port_grid_matches_brute_force() {
        let mut rng = Rng::new(0xdead_beef_cafe_f00d);
        let mut grid = PortGrid::new();
        let mut ports = Vec::new();
        for node_index in 0..2000u32 {
            let node = NodeId::new(format!("n-{node_index}"));
            let count = rng.next_u64() % 5;
            let mut node_ports = Vec::new();
            for port_index in 0..count {
                let port = PortRef {
                    node: node.clone(),
                    port: PortId::new(format!("p-{port_index}")),
                };
                let position = Point::new(
                    quantize(rng.range(-500.0, 2500.0)),
                    quantize(rng.range(-500.0, 2500.0)),
                );
                node_ports.push((
                    port,
                    position,
                    PortSide::Left,
                    (node_index, port_index as u32),
                ));
            }
            if !node_ports.is_empty() {
                ports.extend(node_ports.iter().cloned());
                grid.set_node_ports(&node, node_ports);
            }
        }
        for _ in 0..5000 {
            let point = Point::new(
                quantize(rng.range(-500.0, 2500.0)),
                quantize(rng.range(-500.0, 2500.0)),
            );
            let radius = [0.0, 8.0, 20.0, 50.0][rng.index(4)];
            let expected = brute_nearest(&ports, point, radius, None);
            assert_eq!(grid.nearest(point, radius, None), expected);
        }
    }

    #[test]
    fn port_tie_prefers_lower_order() {
        let mut grid = PortGrid::new();
        let higher = PortRef {
            node: NodeId::new("higher"),
            port: PortId::new("out"),
        };
        let lower = PortRef {
            node: NodeId::new("lower"),
            port: PortId::new("out"),
        };
        let position = Point::new(100.0, 100.0);
        grid.set_node_ports(
            &higher.node,
            vec![(higher.clone(), position, PortSide::Right, (1, 0))],
        );
        grid.set_node_ports(
            &lower.node,
            vec![(lower.clone(), position, PortSide::Right, (0, 0))],
        );
        assert_eq!(
            grid.nearest(position, 5.0, None).map(|hit| hit.port),
            Some(lower)
        );
    }

    #[test]
    fn excluded_port_is_skipped() {
        let mut grid = PortGrid::new();
        let first = PortRef {
            node: NodeId::new("first"),
            port: PortId::new("out"),
        };
        let second = PortRef {
            node: NodeId::new("second"),
            port: PortId::new("in"),
        };
        let position = Point::new(100.0, 100.0);
        grid.set_node_ports(
            &first.node,
            vec![(first.clone(), position, PortSide::Right, (0, 0))],
        );
        grid.set_node_ports(
            &second.node,
            vec![(second.clone(), position, PortSide::Left, (1, 0))],
        );
        assert_eq!(
            grid.nearest(position, 5.0, Some(&first))
                .map(|hit| hit.port),
            Some(second)
        );
    }

    #[test]
    fn invalid_radius_returns_none() {
        let mut grid = PortGrid::new();
        let port = PortRef {
            node: NodeId::new("node"),
            port: PortId::new("out"),
        };
        let node = port.node.clone();
        grid.set_node_ports(
            &node,
            vec![(port, Point::new(0.0, 0.0), PortSide::Right, (0, 0))],
        );
        assert_eq!(grid.nearest(Point::new(0.0, 0.0), f32::NAN, None), None);
        assert_eq!(grid.nearest(Point::new(0.0, 0.0), -1.0, None), None);
    }

    #[test]
    fn huge_radius_is_bounded() {
        let mut grid = PortGrid::new();
        let port = PortRef {
            node: NodeId::new("node"),
            port: PortId::new("out"),
        };
        let node = port.node.clone();
        grid.set_node_ports(
            &node,
            vec![(port.clone(), Point::new(0.0, 0.0), PortSide::Right, (0, 0))],
        );
        let started = Instant::now();
        let hit = grid.nearest(Point::new(0.0, 0.0), f32::MAX, None);
        assert!(started.elapsed().as_secs() < 1);
        assert_eq!(hit.map(|hit| hit.port), Some(port));
    }

    #[test]
    fn marquee_partial_and_contain_rules() {
        let node = Rect::new(Point::new(0.0, 0.0), Size::new(10.0, 10.0));
        let touching = Rect::new(Point::new(10.0, 0.0), Size::new(10.0, 10.0));
        let overlapping = Rect::new(Point::new(9.0, 0.0), Size::new(10.0, 10.0));
        let containing = Rect::new(Point::new(-1.0, -1.0), Size::new(12.0, 12.0));
        assert!(!marquee_selects(node, touching, MarqueeRule::Partial));
        assert!(marquee_selects(node, overlapping, MarqueeRule::Partial));
        assert!(marquee_selects(node, containing, MarqueeRule::Partial));
        assert!(marquee_selects(node, containing, MarqueeRule::Contain));
        assert!(marquee_selects(node, node, MarqueeRule::Contain));
        assert!(!marquee_selects(node, overlapping, MarqueeRule::Contain));
        let point_node = Rect::new(Point::new(5.0, 5.0), Size::default());
        assert!(!marquee_selects(
            point_node,
            overlapping,
            MarqueeRule::Partial
        ));
        assert!(marquee_selects(
            point_node,
            Rect::new(Point::new(0.0, 0.0), Size::new(10.0, 10.0)),
            MarqueeRule::Contain
        ));
    }

    #[test]
    #[ignore]
    fn port_query_timing_report() {
        let mut rng = Rng::new(0x0123_4567_89ab_cdef);
        let mut grid = PortGrid::new();
        for node_index in 0..5000u32 {
            let node = NodeId::new(format!("n-{node_index}"));
            let ports = (0..4u32)
                .map(|port_index| {
                    (
                        PortRef {
                            node: node.clone(),
                            port: PortId::new(format!("p-{port_index}")),
                        },
                        Point::new(
                            quantize(rng.range(0.0, 8000.0)),
                            quantize(rng.range(0.0, 8000.0)),
                        ),
                        PortSide::Right,
                        (node_index, port_index),
                    )
                })
                .collect();
            grid.set_node_ports(&node, ports);
        }
        let mut durations = Vec::with_capacity(10_000);
        let mut hits = 0usize;
        for _ in 0..10_000 {
            let point = Point::new(
                quantize(rng.range(0.0, 8000.0)),
                quantize(rng.range(0.0, 8000.0)),
            );
            let started = Instant::now();
            if grid.nearest(point, 20.0, None).is_some() {
                hits += 1;
            }
            durations.push(started.elapsed().as_micros());
        }
        durations.sort_unstable();
        let total: u128 = durations.iter().sum();
        let average = total as f64 / durations.len() as f64;
        let p95 = durations[durations.len() * 95 / 100];
        writeln!(
            std::io::stderr(),
            "port query: {hits} hits, average {average:.2} us, p95 {p95} us"
        )
        .unwrap();
    }

    #[test]
    fn port_grid_nearest_if_ignores_non_finite_query_point() {
        let mut grid = PortGrid::new();
        let node = NodeId::new("n0");
        grid.set_node_ports(
            &node,
            vec![(
                PortRef {
                    node: node.clone(),
                    port: PortId::new("p0"),
                },
                Point::new(10.0, 10.0),
                PortSide::Right,
                (0, 0),
            )],
        );
        assert!(
            grid.nearest(Point::new(f32::NAN, 10.0), 20.0, None)
                .is_none()
        );
        assert!(
            grid.nearest(Point::new(10.0, f32::INFINITY), 20.0, None)
                .is_none()
        );
        assert!(grid.nearest(Point::new(10.0, 10.0), 20.0, None).is_some());
    }
}
