use canvas::{
    ArrangeScope, CanvasCommand, CanvasDocument, CanvasError, CanvasSession, NodeId, Point, Size,
};
use serde_json::{Value, json};
use std::collections::HashMap;

fn parse_document(value: Value) -> CanvasDocument {
    CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn size(width: f64, height: f64) -> Size {
    Size::new(width, height).unwrap()
}

fn measured(items: &[(&str, f64, f64)]) -> Vec<(NodeId, Size)> {
    items
        .iter()
        .map(|(name, width, height)| (id(name), size(*width, *height)))
        .collect()
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x, y).unwrap()
}

fn node(id: &str, x: f64, y: f64) -> Value {
    json!({
        "id": id,
        "type": "testNode",
        "position": {"x": x, "y": y},
        "data": {"label": id}
    })
}

#[test]
fn layout_preserves_rank_and_component_rules() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [
            node("a", 0.0, 0.0),
            node("b", 200.0, 30.0),
            node("c", 0.0, 300.0),
            {
                "id": "group",
                "type": "canvasGroup",
                "position": {"x": 400, "y": 0},
                "style": {"width": "220px", "height": "160px"},
                "data": {"label": "group"}
            },
            {
                "id": "child",
                "type": "testNode",
                "parentNode": "group",
                "position": {"x": 20, "y": 30},
                "data": {"label": "child"}
            }
        ],
        "edges": [
            {"id": "ab", "source": "a", "target": "b", "sourceHandle": "out", "targetHandle": "in"}
        ],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[
        ("a", 100.0, 50.0),
        ("b", 120.0, 60.0),
        ("c", 80.0, 40.0),
        ("group", 220.0, 160.0),
        ("child", 50.0, 50.0),
    ]);
    let input = document
        .arrangement_input(ArrangeScope::All, &measured, Some(size(1400.0, 900.0)))
        .unwrap();
    let arrangement = input.compute().unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    let source = session
        .document()
        .node(&id("a"))
        .unwrap()
        .position()
        .unwrap();
    let target = session
        .document()
        .node(&id("b"))
        .unwrap()
        .position()
        .unwrap();
    assert!(source.x() < target.x());
    let child = session.document().node(&id("child")).unwrap();
    assert_eq!(child.position().unwrap().x(), 20.0);
    assert_eq!(child.position().unwrap().y(), 30.0);
    for name in ["a", "b", "c", "group"] {
        let position = session
            .document()
            .node(&id(name))
            .unwrap()
            .position()
            .unwrap();
        assert!(position.x().is_finite());
        assert!(position.y().is_finite());
    }
    let boxes = [
        ("a", (100.0, 50.0)),
        ("b", (120.0, 60.0)),
        ("c", (80.0, 40.0)),
        ("group", (220.0, 160.0)),
    ]
    .map(|(name, size)| {
        let position = session
            .document()
            .node(&id(name))
            .unwrap()
            .position()
            .unwrap();
        (position.x(), position.y(), size.0, size.1)
    });
    for left in 0..boxes.len() {
        for right in left + 1..boxes.len() {
            let first = boxes[left];
            let second = boxes[right];
            assert!(
                first.0 + first.2 <= second.0
                    || second.0 + second.2 <= first.0
                    || first.1 + first.3 <= second.1
                    || second.1 + second.3 <= first.1
            );
        }
    }
}

#[test]
fn full_layout_separates_nodes_in_the_same_rank() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [node("a", 0.0, 0.0), node("b", 0.0, 10.0), node("c", 0.0, 20.0)],
        "edges": [{"source": "a", "target": "b"}, {"source": "a", "target": "c"}],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[("a", 240.0, 50.0), ("b", 40.0, 400.0), ("c", 80.0, 400.0)]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None)
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    let [source, first, second] = ["a", "b", "c"].map(|id_text| {
        session
            .document()
            .node(&id(id_text))
            .unwrap()
            .position()
            .unwrap()
    });
    assert_eq!(first.x(), second.x());
    assert!(first.x() >= source.x() + 240.0 + 160.0);
    assert!((first.y() - second.y()).abs() >= 400.0 + 100.0);
}

#[test]
fn selection_layout_validates_only_participating_parents() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [
            node("a", 0.0, 0.0),
            node("b", 0.0, 100.0),
            {
                "id": "orphan",
                "type": "testNode",
                "parentNode": "bad/parent",
                "position": {"x": 0, "y": 400}
            }
        ],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[("a", 50.0, 50.0), ("b", 50.0, 50.0), ("orphan", 50.0, 50.0)]);
    assert!(matches!(
        document.arrangement_input(
            ArrangeScope::Horizontal(vec![id("a"), id("orphan")]),
            &measured,
            None,
        ),
        Err(CanvasError::InvalidCommand)
    ));
    let arrangement = document
        .arrangement_input(
            ArrangeScope::Horizontal(vec![id("a"), id("b")]),
            &measured,
            None,
        )
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    let document = session.document();
    assert_eq!(
        document.node(&id("b")).unwrap().position(),
        Some(point(130.0, 0.0))
    );
    assert_eq!(
        document.node(&id("orphan")).unwrap().parent(),
        Some("bad/parent")
    );
}

#[test]
fn selection_layout_preserves_parent_links_and_group_bounds() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [
            {
                "id": "group",
                "type": "canvasGroup",
                "position": {"x": 100, "y": 50},
                "style": {"width": "300px", "height": "220px"},
                "data": {"label": "group"}
            },
            {
                "id": "a",
                "type": "testNode",
                "parentNode": "group",
                "position": {"x": 40, "y": 50},
                "data": {"label": "a"}
            },
            {
                "id": "b",
                "type": "testNode",
                "parentNode": "group",
                "position": {"x": 120, "y": 140},
                "data": {"label": "b"}
            }
        ],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[
        ("a", 50.0, 50.0),
        ("b", 70.0, 60.0),
        ("group", 300.0, 220.0),
    ]);
    let input = document
        .arrangement_input(
            ArrangeScope::Horizontal(vec![id("a"), id("b")]),
            &measured,
            None,
        )
        .unwrap();
    let arrangement = input.compute().unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    let group = session.document().node(&id("group")).unwrap();
    let a = session.document().node(&id("a")).unwrap();
    let b = session.document().node(&id("b")).unwrap();
    assert_eq!(a.parent(), Some("group"));
    assert_eq!(b.parent(), Some("group"));
    let world_a = group.position().unwrap().x() + a.position().unwrap().x();
    let world_b = group.position().unwrap().x() + b.position().unwrap().x();
    assert!(world_a < world_b);
    assert!(
        group.fields()["style"]["width"]
            .as_str()
            .unwrap()
            .ends_with("px")
    );
    assert!(
        group.fields()["style"]["height"]
            .as_str()
            .unwrap()
            .ends_with("px")
    );
    session.undo().unwrap().unwrap();
    let restored_a = session
        .document()
        .node(&id("a"))
        .unwrap()
        .position()
        .unwrap();
    assert_eq!(restored_a.x(), 40.0);
    assert_eq!(restored_a.y(), 50.0);
}

#[test]
fn layout_fixture_is_usable() {
    let fixture: Value =
        serde_json::from_slice(include_bytes!("fixtures/legacy-layout.json")).unwrap();
    let document =
        CanvasDocument::parse(&serde_json::to_vec(&fixture["document"]).unwrap()).unwrap();
    let measured = fixture["measured"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                id(item["id"].as_str().unwrap()),
                size(
                    item["width"].as_f64().unwrap(),
                    item["height"].as_f64().unwrap(),
                ),
            )
        })
        .collect::<Vec<_>>();
    let available = size(
        fixture["available"]["width"].as_f64().unwrap(),
        fixture["available"]["height"].as_f64().unwrap(),
    );
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, Some(available))
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    assert!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .is_some()
    );
}

#[test]
fn layout_refuses_missing_dimensions_or_immovable_nodes() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [node("a", 0.0, 0.0)],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    assert!(matches!(
        document.arrangement_input(ArrangeScope::All, &[], None),
        Err(CanvasError::MissingDimensions)
    ));
    let measured = measured(&[("a", 100.0, 50.0)]);
    assert!(
        document
            .arrangement_input(ArrangeScope::All, &measured, None)
            .is_ok()
    );

    let locked = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [{
            "id": "a",
            "type": "testNode",
            "draggable": false,
            "position": {"x": 0, "y": 0},
            "data": {"label": "a"}
        }],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    assert!(matches!(
        locked.arrangement_input(ArrangeScope::All, &measured, None),
        Err(CanvasError::NotMovable)
    ));

    let broken_parent = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [{
            "id": "a",
            "type": "testNode",
            "parentNode": "a/b",
            "position": {"x": 0, "y": 0},
            "data": {"label": "a"}
        }],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    assert!(matches!(
        broken_parent.arrangement_input(ArrangeScope::All, &measured, None),
        Err(CanvasError::InvalidCommand)
    ));
}

#[test]
fn stale_layout_cannot_be_applied() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [node("a", 0.0, 0.0), node("b", 200.0, 0.0)],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[("a", 100.0, 50.0), ("b", 100.0, 50.0)]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None)
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 10.0))],
        })
        .unwrap();
    let before = session
        .document()
        .node(&id("b"))
        .unwrap()
        .position()
        .unwrap();
    let result = session.apply(CanvasCommand::Arrange {
        arrangement,
        expected_revision: 0,
    });
    assert!(matches!(result, Err(CanvasError::StaleArrangement)));
    let after = session
        .document()
        .node(&id("b"))
        .unwrap()
        .position()
        .unwrap();
    assert_eq!(before, after);
}

struct MultirowLayout {
    session: CanvasSession,
    sizes: HashMap<String, Size>,
    components: Vec<Vec<String>>,
}

#[derive(Clone, Copy)]
struct Rectangle {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

impl Rectangle {
    fn right(self) -> f64 {
        self.left + self.width
    }

    fn bottom(self) -> f64 {
        self.top + self.height
    }

    fn overlaps(self, other: Rectangle) -> bool {
        self.left < other.right()
            && other.left < self.right()
            && self.top < other.bottom()
            && other.top < self.bottom()
    }
}

impl MultirowLayout {
    fn rectangle(&self, name: &str) -> Rectangle {
        let position = self
            .session
            .document()
            .node(&id(name))
            .unwrap()
            .position()
            .unwrap();
        let size = self.sizes[name];
        Rectangle {
            left: position.x(),
            top: position.y(),
            width: size.width(),
            height: size.height(),
        }
    }

    fn ranks(&self, component: &[String]) -> Vec<Vec<String>> {
        let mut ranks: Vec<(f64, Vec<String>)> = Vec::new();
        for name in component {
            let left = self.rectangle(name).left;
            match ranks.iter_mut().find(|(rank_left, _)| *rank_left == left) {
                Some((_, names)) => names.push(name.clone()),
                None => ranks.push((left, vec![name.clone()])),
            }
        }
        ranks.sort_by(|left, right| left.0.total_cmp(&right.0));
        for (_, names) in &mut ranks {
            names.sort_by(|left, right| {
                self.rectangle(left)
                    .top
                    .total_cmp(&self.rectangle(right).top)
            });
        }
        ranks.into_iter().map(|(_, names)| names).collect()
    }

    fn bounds(&self, names: &[String]) -> Rectangle {
        let rectangles = names
            .iter()
            .map(|name| self.rectangle(name))
            .collect::<Vec<_>>();
        let left = rectangles
            .iter()
            .map(|rectangle| rectangle.left)
            .fold(f64::INFINITY, f64::min);
        let top = rectangles
            .iter()
            .map(|rectangle| rectangle.top)
            .fold(f64::INFINITY, f64::min);
        let right = rectangles
            .iter()
            .map(|rectangle| rectangle.right())
            .fold(f64::NEG_INFINITY, f64::max);
        let bottom = rectangles
            .iter()
            .map(|rectangle| rectangle.bottom())
            .fold(f64::NEG_INFINITY, f64::max);
        Rectangle {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }

    fn root_names(&self) -> Vec<&String> {
        self.components.iter().flatten().collect()
    }
}

const DAGRE_RANKS: &[&[&[&str]]] = &[
    &[
        &["a0", "a1"],
        &["b0", "b1", "b2"],
        &["c0", "c1"],
        &["d0", "d1"],
    ],
    &[&["g"], &["e0"], &["e1"]],
    &[&["h0"], &["h1"], &["h2"]],
];

fn multirow_layout() -> MultirowLayout {
    let fixture: Value =
        serde_json::from_slice(include_bytes!("fixtures/layout-multirow.json")).unwrap();
    let document =
        CanvasDocument::parse(&serde_json::to_vec(&fixture["document"]).unwrap()).unwrap();
    let measured = fixture["measured"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                id(item["id"].as_str().unwrap()),
                size(
                    item["width"].as_f64().unwrap(),
                    item["height"].as_f64().unwrap(),
                ),
            )
        })
        .collect::<Vec<_>>();
    let available = size(
        fixture["available"]["width"].as_f64().unwrap(),
        fixture["available"]["height"].as_f64().unwrap(),
    );
    let components = fixture["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|component| {
            component
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, Some(available))
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    MultirowLayout {
        session,
        sizes: measured
            .into_iter()
            .map(|(node_id, node_size)| (node_id.as_str().to_owned(), node_size))
            .collect(),
        components,
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn gap_floors(layout: &MultirowLayout) -> (f64, f64) {
    let mut widths = layout
        .root_names()
        .into_iter()
        .map(|name| layout.sizes[name].width())
        .collect::<Vec<_>>();
    let mut heights = layout
        .root_names()
        .into_iter()
        .map(|name| layout.sizes[name].height())
        .collect::<Vec<_>>();
    let node_gap = (median(&mut heights) / 4.0).clamp(96.0, 160.0);
    let rank_gap = (median(&mut widths) / 2.0).clamp(160.0, 320.0);
    (node_gap, rank_gap)
}

#[test]
fn multirow_layout_has_no_overlaps() {
    let layout = multirow_layout();
    let roots = layout.root_names();
    for (index, first) in roots.iter().enumerate() {
        for second in &roots[index + 1..] {
            assert!(
                !layout.rectangle(first).overlaps(layout.rectangle(second)),
                "{first} overlaps {second}"
            );
        }
    }
    let mut row_tops = layout
        .components
        .iter()
        .map(|component| layout.bounds(component).top)
        .collect::<Vec<_>>();
    row_tops.sort_by(f64::total_cmp);
    row_tops.dedup();
    assert!(row_tops.len() >= 2);
}

#[test]
fn multirow_layout_respects_gap_floors() {
    let layout = multirow_layout();
    let (node_gap, rank_gap) = gap_floors(&layout);
    assert_eq!((node_gap, rank_gap), (96.0, 160.0));
    for component in &layout.components {
        let ranks = layout.ranks(component);
        for rank in &ranks {
            for pair in rank.windows(2) {
                let first = layout.rectangle(&pair[0]);
                let second = layout.rectangle(&pair[1]);
                assert!(
                    second.top - first.bottom() >= node_gap,
                    "{} and {} are closer than the node gap",
                    pair[0],
                    pair[1]
                );
            }
        }
        for pair in ranks.windows(2) {
            let first = layout.bounds(&pair[0]);
            let second = layout.bounds(&pair[1]);
            assert!(
                second.left - first.right() >= rank_gap,
                "ranks are closer than the rank gap"
            );
        }
    }
}

#[test]
fn components_do_not_cross() {
    let layout = multirow_layout();
    assert!(layout.components.len() >= 3);
    for (index, first) in layout.components.iter().enumerate() {
        for second in &layout.components[index + 1..] {
            assert!(
                !layout.bounds(first).overlaps(layout.bounds(second)),
                "components overlap"
            );
        }
    }
}

#[test]
fn tall_nodes_are_top_aligned_per_rank() {
    let layout = multirow_layout();
    assert_eq!(layout.components.len(), DAGRE_RANKS.len());
    let mut saw_tall_rank = false;
    for (index, component) in layout.components.iter().enumerate() {
        assert_eq!(layout.ranks(component).len(), DAGRE_RANKS[index].len());
        for rank in DAGRE_RANKS[index] {
            let left = layout.rectangle(rank[0]).left;
            for name in *rank {
                assert_eq!(layout.rectangle(name).left, left);
            }
            let mut heights = rank
                .iter()
                .map(|name| layout.sizes[*name].height())
                .collect::<Vec<_>>();
            heights.sort_by(f64::total_cmp);
            if heights[heights.len() - 1] - heights[0] >= 500.0 {
                saw_tall_rank = true;
            }
        }
    }
    assert!(saw_tall_rank);
}

#[test]
fn rank_assignment_matches_dagre_reference() {
    let layout = multirow_layout();
    assert_eq!(layout.components.len(), DAGRE_RANKS.len());
    for (index, component) in layout.components.iter().enumerate() {
        let ranks = layout.ranks(component);
        let actual = ranks;
        let expected = DAGRE_RANKS[index]
            .iter()
            .map(|rank| {
                rank.iter()
                    .map(|name| (*name).to_owned())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }
}
