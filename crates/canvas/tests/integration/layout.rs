use canvas::{
    ArrangeScope, Arrangement, CanvasDocumentV2, CanvasError, CanvasPatch, CanvasSessionV2,
    NodeId, NodeLayoutHint, Point, ProjectionLine, ProjectionPurpose, SemanticNodeRole, Size,
};
use serde_json::{Value, json};
use std::collections::HashMap;

fn parse_document(value: Value) -> CanvasDocumentV2 {
    CanvasDocumentV2::parse(&serde_json::to_vec(&value).unwrap()).unwrap()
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
        "type": "note",
        "position": {"x": x, "y": y},
        "data": {"text": id}
    })
}

fn projection_lines(value: &Value) -> Vec<ProjectionLine> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            ProjectionLine::new(
                id(line["source"].as_str().unwrap()),
                id(line["target"].as_str().unwrap()),
                ProjectionPurpose::StructuralInput,
            )
        })
        .collect()
}

fn apply_arrangement(session: &mut CanvasSessionV2, arrangement: Arrangement) {
    let patches = arrangement.into_patches(session.document()).unwrap();
    session
        .apply(CanvasPatch::new(session.content_revision()).with_patches(patches))
        .unwrap();
}

#[test]
fn layout_preserves_rank_and_component_rules() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("a", 0.0, 0.0),
            node("b", 200.0, 30.0),
            node("c", 0.0, 300.0),
            {
                "id": "group",
                "type": "group",
                "position": {"x": 400, "y": 0},
                "size": {"width": 220, "height": 160},
                "data": {"name": "group"}
            },
            {
                "id": "child",
                "type": "note",
                "parentNode": "group",
                "position": {"x": 20, "y": 30},
                "data": {"text": "child"}
            }
        ]
    }));
    let line = ProjectionLine::new(id("a"), id("b"), ProjectionPurpose::StructuralInput);
    let measured = measured(&[
        ("a", 100.0, 50.0),
        ("b", 120.0, 60.0),
        ("c", 80.0, 40.0),
        ("group", 220.0, 160.0),
        ("child", 50.0, 50.0),
    ]);
    let input = document
        .arrangement_input(
            ArrangeScope::All,
            &measured,
            Some(size(1400.0, 900.0)),
            &[line],
        )
        .unwrap();
    let arrangement = input.compute().unwrap();
    let mut session = CanvasSessionV2::open(document);
    apply_arrangement(&mut session, arrangement);
    let source = session.document().node(&id("a")).unwrap().position();
    let target = session.document().node(&id("b")).unwrap().position();
    assert!(source.x() < target.x());
    let child = session.document().node(&id("child")).unwrap();
    assert_eq!(child.position().x(), 20.0);
    assert_eq!(child.position().y(), 30.0);
    for name in ["a", "b", "c", "group"] {
        let position = session.document().node(&id(name)).unwrap().position();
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
        let position = session.document().node(&id(name)).unwrap().position();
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
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [node("a", 0.0, 0.0), node("b", 0.0, 10.0), node("c", 0.0, 20.0)]
    }));
    let lines = [
        ProjectionLine::new(id("a"), id("b"), ProjectionPurpose::StructuralInput),
        ProjectionLine::new(id("a"), id("c"), ProjectionPurpose::StructuralInput),
    ];
    let measured = measured(&[("a", 240.0, 50.0), ("b", 40.0, 400.0), ("c", 80.0, 400.0)]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None, &lines)
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    apply_arrangement(&mut session, arrangement);
    let [source, first, second] =
        ["a", "b", "c"].map(|id_text| session.document().node(&id(id_text)).unwrap().position());
    assert_eq!(first.x(), second.x());
    assert!(first.x() >= source.x() + 240.0 + 160.0);
    assert!((first.y() - second.y()).abs() >= 400.0 + 100.0);
}

#[test]
fn selection_layout_leaves_unselected_nodes_untouched() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [node("a", 0.0, 0.0), node("b", 0.0, 100.0), node("c", 500.0, 500.0)]
    }));
    let measured = measured(&[("a", 50.0, 50.0), ("b", 50.0, 50.0), ("c", 50.0, 50.0)]);
    let arrangement = document
        .arrangement_input(
            ArrangeScope::Horizontal(vec![id("a"), id("b")]),
            &measured,
            None,
            &[],
        )
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    apply_arrangement(&mut session, arrangement);
    assert_eq!(
        session.document().node(&id("b")).unwrap().position(),
        point(130.0, 0.0)
    );
    assert_eq!(
        session.document().node(&id("c")).unwrap().position(),
        point(500.0, 500.0)
    );
}

#[test]
fn selection_layout_preserves_parent_links_and_group_bounds() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            {
                "id": "group",
                "type": "group",
                "position": {"x": 100, "y": 50},
                "size": {"width": 300, "height": 220},
                "data": {"name": "group"}
            },
            {
                "id": "a",
                "type": "note",
                "parentNode": "group",
                "position": {"x": 40, "y": 50},
                "data": {"text": "a"}
            },
            {
                "id": "b",
                "type": "note",
                "parentNode": "group",
                "position": {"x": 120, "y": 140},
                "data": {"text": "b"}
            }
        ]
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
            &[],
        )
        .unwrap();
    let arrangement = input.compute().unwrap();
    let mut session = CanvasSessionV2::open(document);
    apply_arrangement(&mut session, arrangement);
    let group = session.document().node(&id("group")).unwrap();
    let a = session.document().node(&id("a")).unwrap();
    let b = session.document().node(&id("b")).unwrap();
    assert_eq!(a.parent(), Some(&id("group")));
    assert_eq!(b.parent(), Some(&id("group")));
    let world_a = group.position().x() + a.position().x();
    let world_b = group.position().x() + b.position().x();
    assert!(world_a < world_b);
    let group_size = group.size().unwrap();
    assert!(group_size.width() > 0.0);
    assert!(group_size.height() > 0.0);
    assert!(group.size() != Some(size(300.0, 220.0)));
}

#[test]
fn layout_fixture_is_usable() {
    let fixture: Value =
        serde_json::from_slice(include_bytes!("../fixtures/legacy-layout.json")).unwrap();
    let document =
        CanvasDocumentV2::parse(&serde_json::to_vec(&fixture["document"]).unwrap()).unwrap();
    let lines = projection_lines(&fixture["projectionLines"]);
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
        .arrangement_input(ArrangeScope::All, &measured, Some(available), &lines)
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    apply_arrangement(&mut session, arrangement);
    assert!(session.document().node(&id("a")).is_some());
    assert!(session.document().node(&id("b")).is_some());
    assert!(session.document().node(&id("group")).is_some());
}

#[test]
fn layout_refuses_missing_dimensions_or_broken_parents() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [node("a", 0.0, 0.0)]
    }));
    assert!(matches!(
        document.arrangement_input(ArrangeScope::All, &[], None, &[]),
        Err(CanvasError::MissingDimensions)
    ));
    let measured = measured(&[("a", 100.0, 50.0)]);
    assert!(
        document
            .arrangement_input(ArrangeScope::All, &measured, None, &[])
            .is_ok()
    );

    let two_roots = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [node("a", 0.0, 0.0), node("b", 200.0, 0.0)]
    }));
    assert!(matches!(
        two_roots.arrangement_input(ArrangeScope::All, &measured, None, &[]),
        Err(CanvasError::MissingDimensions)
    ));

    let broken_parent = json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [{
            "id": "a",
            "type": "note",
            "parentNode": "missing",
            "position": {"x": 0, "y": 0},
            "data": {"text": "a"}
        }]
    });
    assert!(matches!(
        CanvasDocumentV2::parse(&serde_json::to_vec(&broken_parent).unwrap()),
        Err(CanvasError::InvalidDocument("parent"))
    ));
}

#[test]
fn whole_graph_arrangement_is_deterministic() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [node("a", 0.0, 0.0), node("b", 200.0, 30.0), node("c", 0.0, 300.0)]
    }));
    let lines = [
        ProjectionLine::new(id("a"), id("b"), ProjectionPurpose::StructuralInput),
        ProjectionLine::new(id("b"), id("c"), ProjectionPurpose::StructuralInput),
    ];
    let measured = measured(&[("a", 100.0, 50.0), ("b", 120.0, 60.0), ("c", 80.0, 40.0)]);
    let first = document
        .arrangement_input(
            ArrangeScope::All,
            &measured,
            Some(size(1400.0, 900.0)),
            &lines,
        )
        .unwrap()
        .compute()
        .unwrap();
    let second = document
        .arrangement_input(
            ArrangeScope::All,
            &measured,
            Some(size(1400.0, 900.0)),
            &lines,
        )
        .unwrap()
        .compute()
        .unwrap();
    assert_eq!(first.positions(), second.positions());
    assert_eq!(
        first.into_patches(&document).unwrap().len(),
        second.into_patches(&document).unwrap().len()
    );
}

#[test]
fn stale_layout_cannot_be_applied() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [node("a", 0.0, 0.0), node("b", 200.0, 0.0)]
    }));
    let measured = measured(&[("a", 100.0, 50.0), ("b", 100.0, 50.0)]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None, &[])
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(canvas::ViewPatch::MoveNode {
                node: id("a"),
                position: point(10.0, 10.0),
            }),
        )
        .unwrap();
    let before = session.document().node(&id("b")).unwrap().position();
    let patches = arrangement.into_patches(session.document()).unwrap();
    let result = session.apply(CanvasPatch::new(0).with_patches(patches));
    assert!(matches!(result, Err(CanvasError::StaleArrangement)));
    let after = session.document().node(&id("b")).unwrap().position();
    assert_eq!(before, after);
}

struct MultirowLayout {
    session: CanvasSessionV2,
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
        let position = self.session.document().node(&id(name)).unwrap().position();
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
        serde_json::from_slice(include_bytes!("../fixtures/layout-multirow.json")).unwrap();
    let document =
        CanvasDocumentV2::parse(&serde_json::to_vec(&fixture["document"]).unwrap()).unwrap();
    let lines = projection_lines(&fixture["projectionLines"]);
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
        .arrangement_input(ArrangeScope::All, &measured, Some(available), &lines)
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    apply_arrangement(&mut session, arrangement);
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

fn arrangement_points(arrangement: &Arrangement) -> HashMap<NodeId, Point> {
    arrangement.positions().iter().cloned().collect()
}

#[test]
fn smart_layout_places_structural_inputs_above_prompt_inputs() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("prompt", 0.0, 0.0),
            node("structural", 0.0, 0.0),
            node("target", 600.0, 0.0)
        ]
    }));
    let lines = [
        ProjectionLine::new(
            id("structural"),
            id("target"),
            ProjectionPurpose::StructuralInput,
        ),
        ProjectionLine::new(id("prompt"), id("target"), ProjectionPurpose::Prompt),
    ];
    let measured = measured(&[
        ("structural", 200.0, 120.0),
        ("prompt", 200.0, 120.0),
        ("target", 200.0, 120.0),
    ]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None, &lines)
        .unwrap()
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let structural = positions[&id("structural")];
    let prompt = positions[&id("prompt")];
    assert_eq!(structural.x(), prompt.x());
    assert!(structural.y() < prompt.y());
}

#[test]
fn smart_layout_orders_a_rank_by_semantic_role() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("document", 0.0, 0.0),
            node("location", 0.0, 0.0),
            node("character", 0.0, 0.0),
            node("target", 600.0, 0.0)
        ]
    }));
    let lines = [
        ProjectionLine::new(id("character"), id("target"), ProjectionPurpose::StructuralInput),
        ProjectionLine::new(id("location"), id("target"), ProjectionPurpose::StructuralInput),
        ProjectionLine::new(id("document"), id("target"), ProjectionPurpose::StructuralInput),
    ];
    let measured = measured(&[
        ("character", 200.0, 120.0),
        ("location", 200.0, 120.0),
        ("document", 200.0, 120.0),
        ("target", 200.0, 120.0),
    ]);
    let hints = [
        (
            id("character"),
            NodeLayoutHint::new(SemanticNodeRole::Character),
        ),
        (
            id("location"),
            NodeLayoutHint::new(SemanticNodeRole::Location),
        ),
        (
            id("document"),
            NodeLayoutHint::new(SemanticNodeRole::Document),
        ),
    ];
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None, &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let character = positions[&id("character")];
    let location = positions[&id("location")];
    let document = positions[&id("document")];
    assert_eq!(character.x(), location.x());
    assert_eq!(location.x(), document.x());
    assert!(character.y() < location.y());
    assert!(location.y() < document.y());
}

#[test]
fn smart_layout_clusters_isolated_nodes_below_connected_flows() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("flow-a", 0.0, 0.0),
            node("flow-b", 600.0, 0.0),
            node("hero", 0.0, 900.0),
            node("hero-2", 100.0, 900.0),
            node("plate", 200.0, 900.0)
        ]
    }));
    let lines = [ProjectionLine::new(
        id("flow-a"),
        id("flow-b"),
        ProjectionPurpose::StructuralInput,
    )];
    let measured = measured(&[
        ("flow-a", 200.0, 120.0),
        ("flow-b", 200.0, 120.0),
        ("hero", 120.0, 80.0),
        ("hero-2", 120.0, 80.0),
        ("plate", 160.0, 120.0),
    ]);
    let hints = [
        (id("hero"), NodeLayoutHint::new(SemanticNodeRole::Character)),
        (
            id("hero-2"),
            NodeLayoutHint::new(SemanticNodeRole::Character),
        ),
        (id("plate"), NodeLayoutHint::new(SemanticNodeRole::Media)),
    ];
    let available = Some(size(4000.0, 2000.0));
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, available, &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let sizes = measured.iter().cloned().collect::<HashMap<_, _>>();
    let rectangle = |name: &str| {
        let position = positions[&id(name)];
        let size = sizes[&id(name)];
        Rectangle {
            left: position.x(),
            top: position.y(),
            width: size.width(),
            height: size.height(),
        }
    };
    let flow_a = rectangle("flow-a");
    let flow_b = rectangle("flow-b");
    let hero = rectangle("hero");
    let hero_two = rectangle("hero-2");
    let plate = rectangle("plate");
    assert!(flow_a.left < flow_b.left);
    assert!(hero.top >= flow_a.bottom());
    assert!(hero.top >= flow_b.bottom());
    assert_eq!(hero.top, hero_two.top);
    assert!(hero.left < hero_two.left);
    assert!(plate.left > hero_two.left);
    let boxes = [flow_a, flow_b, hero, hero_two, plate];
    for (index, first) in boxes.iter().enumerate() {
        for second in &boxes[index + 1..] {
            assert!(!first.overlaps(*second));
        }
    }
}

#[test]
fn smart_selection_arranges_selected_nodes_and_resizes_the_parent_group() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            {
                "id": "group",
                "type": "group",
                "position": {"x": 100, "y": 50},
                "size": {"width": 300, "height": 220},
                "data": {"name": "group"}
            },
            {
                "id": "a",
                "type": "note",
                "parentNode": "group",
                "position": {"x": 40, "y": 30},
                "data": {"text": "a"}
            },
            {
                "id": "b",
                "type": "note",
                "parentNode": "group",
                "position": {"x": 140, "y": 140},
                "data": {"text": "b"}
            },
            node("outside", 700.0, 400.0)
        ]
    }));
    let line = ProjectionLine::new(id("a"), id("b"), ProjectionPurpose::StructuralInput);
    let measured = measured(&[
        ("a", 100.0, 60.0),
        ("b", 100.0, 60.0),
        ("group", 300.0, 220.0),
        ("outside", 80.0, 80.0),
    ]);
    let arrangement = document
        .arrangement_input(
            ArrangeScope::SmartSelection(vec![id("a"), id("b")]),
            &measured,
            None,
            &[line],
        )
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    apply_arrangement(&mut session, arrangement);
    let group = session.document().node(&id("group")).unwrap();
    let a = session.document().node(&id("a")).unwrap();
    let b = session.document().node(&id("b")).unwrap();
    let outside = session.document().node(&id("outside")).unwrap();
    assert_eq!(a.parent(), Some(&id("group")));
    assert_eq!(b.parent(), Some(&id("group")));
    assert_eq!(outside.position(), point(700.0, 400.0));
    let world_a = Point::new(group.position().x() + a.position().x(), group.position().y() + a.position().y()).unwrap();
    let world_b = Point::new(group.position().x() + b.position().x(), group.position().y() + b.position().y()).unwrap();
    assert!(world_a.x() < world_b.x());
    let group_size = group.size().expect("group size");
    assert_ne!(group_size, size(300.0, 220.0));
    assert!(group_size.width() > 0.0);
    assert!(group_size.height() > 0.0);
    let first = Rectangle {
        left: world_a.x(),
        top: world_a.y(),
        width: 100.0,
        height: 60.0,
    };
    let second = Rectangle {
        left: world_b.x(),
        top: world_b.y(),
        width: 100.0,
        height: 60.0,
    };
    assert!(!first.overlaps(second));
}

#[test]
fn smart_layout_places_fan_out_hubs_in_left_rail_and_keeps_sequence_left_to_right() {
    let mut nodes = vec![node("hub-character", 0.0, 0.0), node("hub-style", 0.0, 120.0)];
    let mut measured_items = vec![("hub-character", 200.0, 100.0), ("hub-style", 200.0, 100.0)];
    let mut lines = Vec::new();
    let mut shot_names = Vec::new();
    for index in 1..=12 {
        let name = format!("shot-{index:02}");
        nodes.push(node(&name, (index as f64) * 300.0, 0.0));
        measured_items.push((Box::leak(name.clone().into_boxed_str()), 240.0, 140.0));
        lines.push(ProjectionLine::new(
            id("hub-character"),
            id(&name),
            ProjectionPurpose::StructuralInput,
        ));
        if index % 2 == 0 {
            lines.push(ProjectionLine::new(
                id("hub-style"),
                id(&name),
                ProjectionPurpose::Prompt,
            ));
        }
        shot_names.push(name);
    }
    for pair in shot_names.windows(2) {
        lines.push(ProjectionLine::new(
            id(&pair[0]),
            id(&pair[1]),
            ProjectionPurpose::Sequence,
        ));
    }
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": nodes,
    }));
    let measured_vec = measured(&measured_items);
    let hints = [
        (
            id("hub-character"),
            NodeLayoutHint::new(SemanticNodeRole::Character),
        ),
        (
            id("hub-style"),
            NodeLayoutHint::new(SemanticNodeRole::Style),
        ),
    ];
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured_vec, Some(size(1600.0, 900.0)), &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let sizes: HashMap<_, _> = measured_vec.into_iter().collect();
    let mut rects = Vec::new();
    for (node_id, pos) in &positions {
        let node_size = sizes[node_id];
        rects.push(Rectangle {
            left: pos.x(),
            top: pos.y(),
            width: node_size.width(),
            height: node_size.height(),
        });
    }
    for (index, first) in rects.iter().enumerate() {
        for second in &rects[index + 1..] {
            assert!(!first.overlaps(*second));
        }
    }
    let rectangle = |name: &str| {
        let position = positions[&id(name)];
        let node_size = sizes[&id(name)];
        Rectangle {
            left: position.x(),
            top: position.y(),
            width: node_size.width(),
            height: node_size.height(),
        }
    };
    let hub_character = rectangle("hub-character");
    let hub_style = rectangle("hub-style");
    let first_shot = rectangle("shot-01");
    assert!(hub_character.right() < first_shot.left);
    assert!(hub_style.right() < first_shot.left);
    assert!((hub_character.right() - hub_style.right()).abs() < 1.0);
    assert!(hub_character.bottom() <= hub_style.top);
    for pair in shot_names.windows(2) {
        let left = rectangle(&pair[0]);
        let right = rectangle(&pair[1]);
        assert!(left.right() < right.left);
        assert!((left.top - right.top).abs() < 1e-6);
    }
}

#[test]
fn smart_layout_places_global_hubs_in_vertical_left_rail() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("hub-character", 0.0, 0.0),
            node("hub-style", 0.0, 0.0),
            node("a1", 0.0, 0.0),
            node("a2", 0.0, 0.0),
            node("b1", 0.0, 0.0),
            node("b2", 0.0, 0.0)
        ]
    }));
    let mut lines = Vec::new();
    for hub in ["hub-character", "hub-style"] {
        for target in ["a1", "a2", "b1", "b2"] {
            lines.push(ProjectionLine::new(
                id(hub),
                id(target),
                ProjectionPurpose::StructuralInput,
            ));
        }
    }
    lines.push(ProjectionLine::new(
        id("a1"),
        id("a2"),
        ProjectionPurpose::StructuralInput,
    ));
    lines.push(ProjectionLine::new(
        id("b1"),
        id("b2"),
        ProjectionPurpose::StructuralInput,
    ));
    let measured_vec = measured(&[
        ("hub-character", 200.0, 100.0),
        ("hub-style", 160.0, 100.0),
        ("a1", 200.0, 120.0),
        ("a2", 200.0, 120.0),
        ("b1", 200.0, 120.0),
        ("b2", 200.0, 120.0),
    ]);
    let hints = [
        (
            id("hub-character"),
            NodeLayoutHint::new(SemanticNodeRole::Character),
        ),
        (
            id("hub-style"),
            NodeLayoutHint::new(SemanticNodeRole::Style),
        ),
    ];
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured_vec, Some(size(1600.0, 900.0)), &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let sizes: HashMap<_, _> = measured_vec.into_iter().collect();
    let rectangle = |name: &str| {
        let position = positions[&id(name)];
        let node_size = sizes[&id(name)];
        Rectangle {
            left: position.x(),
            top: position.y(),
            width: node_size.width(),
            height: node_size.height(),
        }
    };
    let names = ["hub-character", "hub-style", "a1", "a2", "b1", "b2"];
    for (index, first_name) in names.iter().enumerate() {
        let first = rectangle(first_name);
        for second_name in &names[index + 1..] {
            assert!(
                !first.overlaps(rectangle(second_name)),
                "{first_name} overlaps {second_name}"
            );
        }
    }
    let hub_character = rectangle("hub-character");
    let hub_style = rectangle("hub-style");
    assert!((hub_character.right() - hub_style.right()).abs() < 1.0);
    assert!(hub_character.bottom() <= hub_style.top);
    let hub_right = hub_character.right().max(hub_style.right());
    let a_left = rectangle("a1").left.min(rectangle("a2").left);
    let b_left = rectangle("b1").left.min(rectangle("b2").left);
    assert!(a_left > hub_right);
    assert!(b_left > hub_right);
}

#[test]
fn smart_layout_keeps_hub_only_targets_and_isolated_nodes_clear_of_global_hubs() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("hub", 0.0, 0.0),
            node("a1", 0.0, 0.0),
            node("a2", 0.0, 0.0),
            node("b1", 0.0, 0.0),
            node("b2", 0.0, 0.0),
            node("h1", 0.0, 0.0),
            node("h2", 0.0, 0.0),
            node("iso", 0.0, 0.0)
        ]
    }));
    let mut lines = Vec::new();
    for target in ["a1", "a2", "b1", "b2", "h1", "h2"] {
        lines.push(ProjectionLine::new(
            id("hub"),
            id(target),
            ProjectionPurpose::StructuralInput,
        ));
    }
    lines.push(ProjectionLine::new(
        id("a1"),
        id("a2"),
        ProjectionPurpose::StructuralInput,
    ));
    lines.push(ProjectionLine::new(
        id("b1"),
        id("b2"),
        ProjectionPurpose::StructuralInput,
    ));
    let measured_vec = measured(&[
        ("hub", 200.0, 1200.0),
        ("a1", 200.0, 120.0),
        ("a2", 200.0, 120.0),
        ("b1", 200.0, 120.0),
        ("b2", 200.0, 120.0),
        ("h1", 160.0, 100.0),
        ("h2", 160.0, 100.0),
        ("iso", 120.0, 80.0),
    ]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured_vec, Some(size(4000.0, 2000.0)), &lines)
        .unwrap()
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let sizes: HashMap<_, _> = measured_vec.into_iter().collect();
    let rectangle = |name: &str| {
        let position = positions[&id(name)];
        let node_size = sizes[&id(name)];
        Rectangle {
            left: position.x(),
            top: position.y(),
            width: node_size.width(),
            height: node_size.height(),
        }
    };
    let names = ["hub", "a1", "a2", "b1", "b2", "h1", "h2", "iso"];
    for (index, first_name) in names.iter().enumerate() {
        let first = rectangle(first_name);
        for second_name in &names[index + 1..] {
            assert!(
                !first.overlaps(rectangle(second_name)),
                "{first_name} overlaps {second_name}"
            );
        }
    }
    let hub = rectangle("hub");
    for name in ["a1", "a2", "b1", "b2", "h1", "h2"] {
        assert!(rectangle(name).left > hub.right(), "{name} overlaps hub rail");
    }
    assert!(rectangle("iso").top >= hub.bottom());
}

#[test]
fn smart_layout_centers_short_local_hub_rail_against_tall_flow_body() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("hub", 0.0, 0.0),
            node("t1", 0.0, 0.0),
            node("t2", 0.0, 0.0),
            node("t3", 0.0, 0.0),
            node("t4", 0.0, 0.0)
        ]
    }));
    let mut lines = Vec::new();
    for target in ["t1", "t2", "t3", "t4"] {
        lines.push(ProjectionLine::new(
            id("hub"),
            id(target),
            ProjectionPurpose::StructuralInput,
        ));
    }
    for (source, target) in [("t1", "t2"), ("t1", "t3"), ("t2", "t4"), ("t3", "t4")] {
        lines.push(ProjectionLine::new(
            id(source),
            id(target),
            ProjectionPurpose::StructuralInput,
        ));
    }
    let measured_vec = measured(&[
        ("hub", 200.0, 100.0),
        ("t1", 200.0, 100.0),
        ("t2", 200.0, 800.0),
        ("t3", 200.0, 800.0),
        ("t4", 200.0, 100.0),
    ]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured_vec, Some(size(1600.0, 900.0)), &lines)
        .unwrap()
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let sizes: HashMap<_, _> = measured_vec.into_iter().collect();
    let rectangle = |name: &str| {
        let position = positions[&id(name)];
        let node_size = sizes[&id(name)];
        Rectangle {
            left: position.x(),
            top: position.y(),
            width: node_size.width(),
            height: node_size.height(),
        }
    };
    let names = ["hub", "t1", "t2", "t3", "t4"];
    for (index, first_name) in names.iter().enumerate() {
        let first = rectangle(first_name);
        for second_name in &names[index + 1..] {
            assert!(
                !first.overlaps(rectangle(second_name)),
                "{first_name} overlaps {second_name}"
            );
        }
    }
    let hub = rectangle("hub");
    let flow_top = ["t1", "t2", "t3", "t4"]
        .iter()
        .map(|name| rectangle(name).top)
        .fold(f64::INFINITY, f64::min);
    let flow_bottom = ["t1", "t2", "t3", "t4"]
        .iter()
        .map(|name| rectangle(name).bottom())
        .fold(f64::NEG_INFINITY, f64::max);
    let flow_left = ["t1", "t2", "t3", "t4"]
        .iter()
        .map(|name| rectangle(name).left)
        .fold(f64::INFINITY, f64::min);
    assert!(hub.top > flow_top);
    assert!(hub.bottom() < flow_bottom);
    assert!(hub.right() < flow_left);
}

#[test]
fn smart_layout_scales_to_300_nodes_without_overlaps() {
    let mut nodes = Vec::with_capacity(300);
    let mut measured_items: Vec<(String, f64, f64)> = Vec::with_capacity(300);
    let mut lines = Vec::new();
    for hub_index in 0..6 {
        let hub_name = format!("hub-{hub_index}");
        nodes.push(node(&hub_name, 0.0, (hub_index as f64) * 50.0));
        measured_items.push((hub_name, 200.0, 100.0));
    }
    for scene in 0..10 {
        let mut prev: Option<String> = None;
        for shot in 0..24 {
            let shot_name = format!("scene-{scene}-shot-{shot:02}");
            nodes.push(node(&shot_name, (shot as f64) * 200.0, (scene as f64) * 200.0));
            measured_items.push((shot_name.clone(), 220.0, 120.0));
            let hub_name = format!("hub-{}", scene % 6);
            lines.push(ProjectionLine::new(
                id(&hub_name),
                id(&shot_name),
                ProjectionPurpose::StructuralInput,
            ));
            if let Some(prev_name) = prev {
                lines.push(ProjectionLine::new(
                    id(&prev_name),
                    id(&shot_name),
                    ProjectionPurpose::Sequence,
                ));
            }
            prev = Some(shot_name);
        }
    }
    for iso in 0..54 {
        let iso_name = format!("iso-{iso:02}");
        nodes.push(node(&iso_name, (iso as f64) * 30.0, 2000.0));
        measured_items.push((iso_name, 160.0, 90.0));
    }
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 2,
        "id": "layout-300",
        "name": "Layout 300",
        "nodes": nodes,
    }));
    let measured_vec: Vec<(NodeId, Size)> = measured_items
        .iter()
        .map(|(name, w, h)| (id(name), size(*w, *h)))
        .collect();
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured_vec, Some(size(1920.0, 1080.0)), &lines)
        .unwrap()
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    assert_eq!(positions.len(), 300);
    let sizes: HashMap<_, _> = measured_vec.into_iter().collect();
    let rects: Vec<Rectangle> = positions
        .iter()
        .map(|(node_id, pos)| {
            let node_size = sizes[node_id];
            Rectangle {
                left: pos.x(),
                top: pos.y(),
                width: node_size.width(),
                height: node_size.height(),
            }
        })
        .collect();
    for (index, first) in rects.iter().enumerate() {
        for second in &rects[index + 1..] {
            assert!(!first.overlaps(*second));
        }
    }
}
