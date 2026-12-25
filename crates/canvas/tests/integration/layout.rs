use canvas::{
    ArrangeScope, Arrangement, CanvasDocument, CanvasError, CanvasPatch, CanvasSessionV2,
    NodeId, NodeLayoutHint, Point, ProjectionLine, ProjectionPurpose, SemanticNodeRole, Size,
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
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("a", 0.0, 0.0),
            node("b", 200.0, 30.0),
            node("c", 0.0, 300.0)
        ]
    }));
    let line = ProjectionLine::new(id("a"), id("b"), ProjectionPurpose::StructuralInput);
    let measured = measured(&[
        ("a", 100.0, 50.0),
        ("b", 120.0, 60.0),
        ("c", 80.0, 40.0),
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
    for name in ["a", "b", "c"] {
        let position = session.document().node(&id(name)).unwrap().position();
        assert!(position.x().is_finite());
        assert!(position.y().is_finite());
    }
    let boxes = [
        ("a", (100.0, 50.0)),
        ("b", (120.0, 60.0)),
        ("c", (80.0, 40.0)),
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
        "version": 3,
        "layout": {},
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
        "version": 3,
        "layout": {},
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
fn layout_fixture_is_usable() {
    let fixture: Value =
        serde_json::from_slice(include_bytes!("../fixtures/legacy-layout.json")).unwrap();
    let document =
        CanvasDocument::parse(&serde_json::to_vec(&fixture["document"]).unwrap()).unwrap();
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
    assert!(session.document().node(&id("c")).is_some());
    assert!(session.document().node(&id("child")).is_some());
}

#[test]
fn layout_refuses_missing_dimensions() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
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
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": [node("a", 0.0, 0.0), node("b", 200.0, 0.0)]
    }));
    assert!(matches!(
        two_roots.arrangement_input(ArrangeScope::All, &measured, None, &[]),
        Err(CanvasError::MissingDimensions)
    ));
}

#[test]
fn whole_graph_arrangement_is_deterministic() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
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
        "version": 3,
        "layout": {},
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
    &[&["g0"], &["e0"], &["e1"]],
    &[&["h0"], &["h1"], &["h2"]],
];

fn multirow_layout() -> MultirowLayout {
    let fixture: Value =
        serde_json::from_slice(include_bytes!("../fixtures/layout-multirow.json")).unwrap();
    let document =
        CanvasDocument::parse(&serde_json::to_vec(&fixture["document"]).unwrap()).unwrap();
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
        "version": 3,
        "layout": {},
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
        "version": 3,
        "layout": {},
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
        "version": 3,
        "layout": {},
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
fn smart_selection_arranges_selected_nodes() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("a", 40.0, 30.0),
            node("b", 140.0, 140.0),
            node("outside", 700.0, 400.0)
        ]
    }));
    let line = ProjectionLine::new(id("a"), id("b"), ProjectionPurpose::StructuralInput);
    let measured = measured(&[
        ("a", 100.0, 60.0),
        ("b", 100.0, 60.0),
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
    let a = session.document().node(&id("a")).unwrap();
    let b = session.document().node(&id("b")).unwrap();
    let outside = session.document().node(&id("outside")).unwrap();
    assert_eq!(outside.position(), point(700.0, 400.0));
    assert!(a.position().x() < b.position().x());
    let first = Rectangle {
        left: a.position().x(),
        top: a.position().y(),
        width: 100.0,
        height: 60.0,
    };
    let second = Rectangle {
        left: b.position().x(),
        top: b.position().y(),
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
        "version": 3,
        "layout": {},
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
        "version": 3,
        "layout": {},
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
        "version": 3,
        "layout": {},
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
        "version": 3,
        "layout": {},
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

fn spine_line(source: &str, target: &str, purpose: ProjectionPurpose) -> ProjectionLine {
    ProjectionLine::new(id(source), id(target), purpose)
}

fn spine_rectangle(
    positions: &HashMap<NodeId, Point>,
    sizes: &HashMap<NodeId, Size>,
    name: &str,
) -> Rectangle {
    let position = positions[&id(name)];
    let node_size = sizes[&id(name)];
    Rectangle {
        left: position.x(),
        top: position.y(),
        width: node_size.width(),
        height: node_size.height(),
    }
}

fn spine_assert_no_overlaps(positions: &HashMap<NodeId, Point>, sizes: &HashMap<NodeId, Size>) {
    let mut names: Vec<&NodeId> = positions.keys().collect();
    names.sort();
    for (index, first_name) in names.iter().enumerate() {
        let first = Rectangle {
            left: positions[*first_name].x(),
            top: positions[*first_name].y(),
            width: sizes[*first_name].width(),
            height: sizes[*first_name].height(),
        };
        for second_name in &names[index + 1..] {
            let second = Rectangle {
                left: positions[*second_name].x(),
                top: positions[*second_name].y(),
                width: sizes[*second_name].width(),
                height: sizes[*second_name].height(),
            };
            assert!(
                !first.overlaps(second),
                "{} overlaps {}",
                first_name.as_str(),
                second_name.as_str()
            );
        }
    }
}

#[test]
fn shot_spine_orders_videos_by_sequence_chain_vertically() {
    let names = ["shot-c", "shot-a", "shot-d", "shot-b"];
    let initial = [
        ("shot-c", 500.0, 40.0),
        ("shot-a", 900.0, 10.0),
        ("shot-d", 300.0, 0.0),
        ("shot-b", 100.0, 80.0),
    ];
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": initial
            .iter()
            .map(|(name, x, y)| node(*name, *x, *y))
            .collect::<Vec<_>>(),
    }));
    let lines = vec![
        spine_line("shot-c", "shot-a", ProjectionPurpose::Sequence),
        spine_line("shot-a", "shot-d", ProjectionPurpose::Sequence),
        spine_line("shot-d", "shot-b", ProjectionPurpose::Sequence),
    ];
    let measured = measured(&names.iter().map(|name| (*name, 200.0, 120.0)).collect::<Vec<_>>());
    let hints: Vec<_> = names
        .iter()
        .map(|name| {
            (
                id(*name),
                NodeLayoutHint::new(SemanticNodeRole::GenerationVideo).with_sort_key(*name),
            )
        })
        .collect();
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, Some(size(1600.0, 900.0)), &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let shot_c = positions[&id("shot-c")];
    let shot_a = positions[&id("shot-a")];
    let shot_d = positions[&id("shot-d")];
    let shot_b = positions[&id("shot-b")];
    assert!((shot_c.x() - 100.0).abs() < 1e-6);
    assert!((shot_c.y() - 0.0).abs() < 1e-6);
    assert!((shot_a.x() - 100.0).abs() < 1e-6);
    assert!((shot_d.x() - 100.0).abs() < 1e-6);
    assert!((shot_b.x() - 100.0).abs() < 1e-6);
    assert!(shot_c.y() + 120.0 < shot_a.y());
    assert!(shot_a.y() + 120.0 < shot_d.y());
    assert!(shot_d.y() + 120.0 < shot_b.y());
}

#[test]
fn shot_spine_places_exclusive_references_left_bridge_in_next_row_and_audio_right() {
    let names = [
        "shot-a",
        "shot-b",
        "shot-c",
        "key-a",
        "key-a-deep",
        "anchor-ab",
        "key-c",
        "audio-a",
    ];
    let initial = [
        ("shot-a", 0.0, 0.0),
        ("shot-b", 400.0, 0.0),
        ("shot-c", 800.0, 0.0),
        ("key-a", 0.0, 500.0),
        ("key-a-deep", 200.0, 500.0),
        ("anchor-ab", 400.0, 500.0),
        ("key-c", 800.0, 500.0),
        ("audio-a", 1000.0, 500.0),
    ];
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": initial
            .iter()
            .map(|(name, x, y)| node(*name, *x, *y))
            .collect::<Vec<_>>(),
    }));
    let lines = vec![
        spine_line("shot-a", "shot-b", ProjectionPurpose::Sequence),
        spine_line("shot-b", "shot-c", ProjectionPurpose::Sequence),
        spine_line("key-a", "shot-a", ProjectionPurpose::StructuralInput),
        spine_line("key-a-deep", "key-a", ProjectionPurpose::StructuralInput),
        spine_line("shot-a", "anchor-ab", ProjectionPurpose::StructuralInput),
        spine_line("anchor-ab", "shot-b", ProjectionPurpose::StructuralInput),
        spine_line("key-c", "shot-c", ProjectionPurpose::StructuralInput),
        spine_line("shot-a", "audio-a", ProjectionPurpose::Prompt),
    ];
    let roles = [
        ("shot-a", SemanticNodeRole::GenerationVideo),
        ("shot-b", SemanticNodeRole::GenerationVideo),
        ("shot-c", SemanticNodeRole::GenerationVideo),
        ("key-a", SemanticNodeRole::GenerationImage),
        ("key-a-deep", SemanticNodeRole::GenerationImage),
        ("anchor-ab", SemanticNodeRole::GenerationImage),
        ("key-c", SemanticNodeRole::GenerationImage),
        ("audio-a", SemanticNodeRole::GenerationAudio),
    ];
    let measured = measured(&names.iter().map(|name| (*name, 200.0, 120.0)).collect::<Vec<_>>());
    let hints: Vec<_> = roles
        .iter()
        .map(|(name, role)| (*name, NodeLayoutHint::new(*role).with_sort_key(*name)))
        .map(|(name, hint)| (id(name), hint))
        .collect();
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None, &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let sizes: HashMap<_, _> = measured.into_iter().collect();
    spine_assert_no_overlaps(&positions, &sizes);
    let shot_a = spine_rectangle(&positions, &sizes, "shot-a");
    let shot_b = spine_rectangle(&positions, &sizes, "shot-b");
    let shot_c = spine_rectangle(&positions, &sizes, "shot-c");
    let key_a = spine_rectangle(&positions, &sizes, "key-a");
    let key_a_deep = spine_rectangle(&positions, &sizes, "key-a-deep");
    let anchor_ab = spine_rectangle(&positions, &sizes, "anchor-ab");
    let key_c = spine_rectangle(&positions, &sizes, "key-c");
    let audio_a = spine_rectangle(&positions, &sizes, "audio-a");
    assert!(shot_a.top < shot_b.top);
    assert!(shot_b.top < shot_c.top);
    assert_eq!(shot_a.left, shot_b.left);
    assert_eq!(shot_b.left, shot_c.left);
    assert!(key_a.right() < shot_a.left);
    assert!((key_a.top - shot_a.top).abs() < 1e-6);
    assert!(key_a_deep.right() < key_a.left);
    assert!((key_a_deep.top - shot_a.top).abs() < 1e-6);
    assert!(anchor_ab.right() < shot_b.left);
    assert!((anchor_ab.top - shot_b.top).abs() < 1e-6);
    assert!(anchor_ab.top > shot_a.top);
    assert!(key_c.right() < shot_c.left);
    assert!((key_c.top - shot_c.top).abs() < 1e-6);
    assert!(audio_a.left >= shot_a.right() + 160.0 - 1e-6);
    assert!((audio_a.top - shot_a.top).abs() < 1e-6);
}

#[test]
fn shot_spine_places_shared_entities_in_far_left_lane_at_median_row_center() {
    let names = [
        "shot-1", "shot-2", "shot-3", "shot-4", "hero", "inn", "prop",
    ];
    let initial = [
        ("shot-1", 0.0, 0.0),
        ("shot-2", 300.0, 0.0),
        ("shot-3", 600.0, 0.0),
        ("shot-4", 900.0, 0.0),
        ("hero", 0.0, 600.0),
        ("inn", 200.0, 600.0),
        ("prop", 400.0, 600.0),
    ];
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": initial
            .iter()
            .map(|(name, x, y)| node(*name, *x, *y))
            .collect::<Vec<_>>(),
    }));
    let lines = vec![
        spine_line("shot-1", "shot-2", ProjectionPurpose::Sequence),
        spine_line("shot-2", "shot-3", ProjectionPurpose::Sequence),
        spine_line("shot-3", "shot-4", ProjectionPurpose::Sequence),
        spine_line("hero", "shot-1", ProjectionPurpose::Prompt),
        spine_line("hero", "shot-2", ProjectionPurpose::Prompt),
        spine_line("inn", "shot-2", ProjectionPurpose::Prompt),
        spine_line("inn", "shot-3", ProjectionPurpose::Prompt),
        spine_line("prop", "shot-3", ProjectionPurpose::Prompt),
        spine_line("prop", "shot-4", ProjectionPurpose::Prompt),
    ];
    let roles = [
        ("shot-1", SemanticNodeRole::GenerationVideo),
        ("shot-2", SemanticNodeRole::GenerationVideo),
        ("shot-3", SemanticNodeRole::GenerationVideo),
        ("shot-4", SemanticNodeRole::GenerationVideo),
        ("hero", SemanticNodeRole::Character),
        ("inn", SemanticNodeRole::Location),
        ("prop", SemanticNodeRole::Prop),
    ];
    let measured = measured(&names.iter().map(|name| (*name, 200.0, 120.0)).collect::<Vec<_>>());
    let hints: Vec<_> = roles
        .iter()
        .map(|(name, role)| (*name, NodeLayoutHint::new(*role).with_sort_key(*name)))
        .map(|(name, hint)| (id(name), hint))
        .collect();
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None, &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let sizes: HashMap<_, _> = measured.into_iter().collect();
    spine_assert_no_overlaps(&positions, &sizes);
    let hero = spine_rectangle(&positions, &sizes, "hero");
    let inn = spine_rectangle(&positions, &sizes, "inn");
    let prop = spine_rectangle(&positions, &sizes, "prop");
    let shot_1 = spine_rectangle(&positions, &sizes, "shot-1");
    assert!(hero.left < shot_1.left);
    assert!((hero.top - 108.0).abs() < 1e-6);
    assert!((inn.top - 324.0).abs() < 1e-6);
    assert!((prop.top - 540.0).abs() < 1e-6);
    assert!(hero.top < inn.top);
    assert!(inn.top < prop.top);
    assert!((hero.left - inn.left).abs() < 1e-6);
    assert!((inn.left - prop.left).abs() < 1e-6);
}

#[test]
fn shot_spine_places_unconnected_nodes_in_grid_below_spine() {
    let mut names = vec!["shot-a", "shot-b", "key-1", "key-0", "hero"];
    for index in 1..=6 {
        names.push(match index {
            1 => "img-1",
            2 => "img-2",
            3 => "img-3",
            4 => "img-4",
            5 => "img-5",
            _ => "img-6",
        });
    }
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": names
            .iter()
            .enumerate()
            .map(|(index, name)| node(*name, index as f64 * 120.0, 0.0))
            .collect::<Vec<_>>(),
    }));
    let mut lines = vec![
        spine_line("shot-a", "shot-b", ProjectionPurpose::Sequence),
        spine_line("key-1", "shot-a", ProjectionPurpose::StructuralInput),
        spine_line("key-0", "key-1", ProjectionPurpose::StructuralInput),
        spine_line("hero", "shot-a", ProjectionPurpose::Prompt),
        spine_line("hero", "shot-b", ProjectionPurpose::Prompt),
    ];
    let mut roles = vec![
        ("shot-a", SemanticNodeRole::GenerationVideo),
        ("shot-b", SemanticNodeRole::GenerationVideo),
        ("key-1", SemanticNodeRole::GenerationImage),
        ("key-0", SemanticNodeRole::GenerationImage),
        ("hero", SemanticNodeRole::Character),
    ];
    for index in 1..=6 {
        let name = match index {
            1 => "img-1",
            2 => "img-2",
            3 => "img-3",
            4 => "img-4",
            5 => "img-5",
            _ => "img-6",
        };
        roles.push((name, SemanticNodeRole::GenerationImage));
    }
    lines.sort_by(|left, right| {
        left.source()
            .as_str()
            .cmp(right.source().as_str())
            .then_with(|| left.target().as_str().cmp(right.target().as_str()))
    });
    let measured_vec: Vec<(NodeId, Size)> = names
        .iter()
        .map(|name| (id(*name), size(200.0, 120.0)))
        .collect();
    let hints: Vec<_> = roles
        .iter()
        .map(|(name, role)| (*name, NodeLayoutHint::new(*role).with_sort_key(*name)))
        .map(|(name, hint)| (id(name), hint))
        .collect();
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured_vec, None, &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let sizes: HashMap<_, _> = measured_vec.into_iter().collect();
    spine_assert_no_overlaps(&positions, &sizes);
    let shot_b = spine_rectangle(&positions, &sizes, "shot-b");
    let image_names = ["img-1", "img-2", "img-3", "img-4", "img-5", "img-6"];
    let images: Vec<Rectangle> = image_names
        .iter()
        .map(|name| spine_rectangle(&positions, &sizes, name))
        .collect();
    for image in &images {
        assert!(image.top >= shot_b.bottom());
    }
    for image in &images[..4] {
        assert!((image.top - images[0].top).abs() < 1e-6);
    }
    assert!(images[0].left < images[1].left);
    assert!(images[1].left < images[2].left);
    assert!(images[2].left < images[3].left);
    assert!(images[4].top > images[0].top);
    assert!((images[4].left - images[0].left).abs() < 1e-6);
}

#[test]
fn shot_spine_full_episode_topology_has_no_overlaps_and_is_deterministic() {
    let mut nodes = Vec::new();
    let mut measured_vec = Vec::new();
    let mut lines = Vec::new();
    let mut hints = Vec::new();
    let mut push_node = |name: &str,
                         role: SemanticNodeRole,
                         width: f64,
                         height: f64,
                         x: f64,
                         y: f64| {
        nodes.push(node(name, x, y));
        measured_vec.push((id(name), size(width, height)));
        hints.push((id(name), NodeLayoutHint::new(role).with_sort_key(name)));
    };
    for (index, (name, role)) in [
        ("hero", SemanticNodeRole::Character),
        ("partner", SemanticNodeRole::Character),
        ("inn", SemanticNodeRole::Location),
        ("ink", SemanticNodeRole::Style),
    ]
    .into_iter()
    .enumerate()
    {
        push_node(
            name,
            role,
            180.0,
            100.0,
            -(index as f64) * 220.0,
            900.0,
        );
    }
    for index in 1..=8 {
        let name = format!("shot-{index:02}");
        push_node(
            &name,
            SemanticNodeRole::GenerationVideo,
            240.0,
            140.0,
            (index as f64) * 420.0,
            ((index * 37) % 5) as f64 * 40.0,
        );
    }
    for index in 1..=7 {
        let name = format!("anchor-{index:02}");
        push_node(
            &name,
            SemanticNodeRole::GenerationImage,
            200.0,
            120.0,
            (index as f64) * 420.0 + 180.0,
            500.0 + (index as f64) * 30.0,
        );
    }
    for index in 1..=3 {
        let name = format!("exclusive-{index}");
        push_node(
            &name,
            SemanticNodeRole::GenerationImage,
            200.0,
            120.0,
            -(index as f64) * 250.0,
            700.0 + (index as f64) * 40.0,
        );
    }
    push_node("score", SemanticNodeRole::GenerationAudio, 220.0, 100.0, 3400.0, 600.0);
    for index in 1..=6 {
        let name = format!("still-{index:02}");
        push_node(
            &name,
            SemanticNodeRole::GenerationImage,
            160.0,
            120.0,
            (index as f64) * 190.0,
            1400.0,
        );
    }
    for index in 1..=2 {
        let name = format!("doc-{index:02}");
        push_node(
            &name,
            SemanticNodeRole::Document,
            180.0,
            120.0,
            (index as f64) * 230.0,
            1700.0,
        );
    }
    drop(push_node);
    for shot_index in 1..=8 {
        let shot = format!("shot-{shot_index:02}");
        for entity in ["hero", "partner", "inn", "ink"] {
            lines.push(spine_line(entity, &shot, ProjectionPurpose::Prompt));
        }
        if shot_index >= 2 {
            let previous = format!("shot-{:02}", shot_index - 1);
            let anchor = format!("anchor-{:02}", shot_index - 1);
            lines.push(spine_line(&previous, &shot, ProjectionPurpose::Sequence));
            lines.push(spine_line(
                &previous,
                &anchor,
                ProjectionPurpose::StructuralInput,
            ));
            lines.push(spine_line(
                &anchor,
                &shot,
                ProjectionPurpose::StructuralInput,
            ));
        }
    }
    lines.push(spine_line(
        "exclusive-1",
        "shot-03",
        ProjectionPurpose::StructuralInput,
    ));
    lines.push(spine_line(
        "exclusive-2",
        "shot-05",
        ProjectionPurpose::StructuralInput,
    ));
    lines.push(spine_line(
        "exclusive-3",
        "shot-07",
        ProjectionPurpose::StructuralInput,
    ));
    lines.push(spine_line("shot-08", "score", ProjectionPurpose::Prompt));
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": nodes,
    }));
    let first = document
        .arrangement_input(
            ArrangeScope::All,
            &measured_vec,
            Some(size(1600.0, 900.0)),
            &lines,
        )
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let second = document
        .arrangement_input(
            ArrangeScope::All,
            &measured_vec,
            Some(size(1600.0, 900.0)),
            &lines,
        )
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    assert_eq!(first.positions(), second.positions());
    assert_eq!(first.positions().len(), measured_vec.len());
    let positions = arrangement_points(&first);
    let sizes: HashMap<_, _> = measured_vec.into_iter().collect();
    spine_assert_no_overlaps(&positions, &sizes);
    let mut previous_y = f64::NEG_INFINITY;
    let mut previous_x: Option<f64> = None;
    for index in 1..=8 {
        let name = format!("shot-{index:02}");
        let position = positions[&id(&name)];
        assert!(position.y() > previous_y);
        if let Some(x) = previous_x {
            assert!((position.x() - x).abs() < 1e-6);
        }
        previous_x = Some(position.x());
        previous_y = position.y();
    }
    let video_left = positions[&id("shot-01")].x();
    for entity in ["hero", "partner", "inn", "ink"] {
        let rect = spine_rectangle(&positions, &sizes, entity);
        assert!(rect.right() < video_left);
    }
}

#[test]
fn shot_spine_smart_selection_moves_only_selected_nodes_and_keeps_spine_anchor() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": [
            node("shot-a", 40.0, 30.0),
            node("shot-b", 400.0, 140.0),
            node("anchor-ab", 100.0, 600.0),
            node("hero", 300.0, 500.0),
            node("outside", 700.0, 400.0)
        ]
    }));
    let lines = [
        spine_line("shot-a", "shot-b", ProjectionPurpose::Sequence),
        spine_line("shot-a", "anchor-ab", ProjectionPurpose::StructuralInput),
        spine_line("anchor-ab", "shot-b", ProjectionPurpose::StructuralInput),
        spine_line("hero", "shot-a", ProjectionPurpose::Prompt),
        spine_line("hero", "shot-b", ProjectionPurpose::Prompt),
    ];
    let measured = measured(&[
        ("shot-a", 200.0, 120.0),
        ("shot-b", 200.0, 120.0),
        ("anchor-ab", 200.0, 120.0),
        ("hero", 200.0, 120.0),
        ("outside", 80.0, 80.0),
    ]);
    let hints = [
        (
            id("shot-a"),
            NodeLayoutHint::new(SemanticNodeRole::GenerationVideo).with_sort_key("shot-a"),
        ),
        (
            id("shot-b"),
            NodeLayoutHint::new(SemanticNodeRole::GenerationVideo).with_sort_key("shot-b"),
        ),
        (
            id("anchor-ab"),
            NodeLayoutHint::new(SemanticNodeRole::GenerationImage).with_sort_key("anchor-ab"),
        ),
        (
            id("hero"),
            NodeLayoutHint::new(SemanticNodeRole::Character).with_sort_key("hero"),
        ),
    ];
    let arrangement = document
        .arrangement_input(
            ArrangeScope::SmartSelection(vec![
                id("shot-a"),
                id("shot-b"),
                id("anchor-ab"),
                id("hero"),
            ]),
            &measured,
            None,
            &lines,
        )
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    apply_arrangement(&mut session, arrangement);
    let shot_a = session.document().node(&id("shot-a")).unwrap().position();
    let shot_b = session.document().node(&id("shot-b")).unwrap().position();
    let anchor_ab = session
        .document()
        .node(&id("anchor-ab"))
        .unwrap()
        .position();
    let hero = session.document().node(&id("hero")).unwrap().position();
    let outside = session
        .document()
        .node(&id("outside"))
        .unwrap()
        .position();
    assert_eq!(shot_a, point(40.0, 30.0));
    assert!((shot_a.x() - shot_b.x()).abs() < 1e-6);
    assert!(shot_a.y() < shot_b.y());
    assert!(anchor_ab.x() < shot_b.x());
    assert!((anchor_ab.y() - shot_b.y()).abs() < 1e-6);
    assert!(hero.x() < anchor_ab.x());
    assert_eq!(outside, point(700.0, 400.0));
}

#[test]
fn shot_spine_starts_a_sequence_cycle_at_the_first_shot_of_the_film() {
    let names = ["shot-a", "shot-b", "shot-c"];
    let initial = [
        ("shot-a", 0.0, 50.0),
        ("shot-b", 100.0, 0.0),
        ("shot-c", 200.0, 100.0),
    ];
    let document = parse_document(json!({
        "openflowCanvas": true,
        "version": 3,
        "layout": {},
        "id": "layout",
        "name": "Layout",
        "nodes": initial
            .iter()
            .map(|(name, x, y)| node(*name, *x, *y))
            .collect::<Vec<_>>(),
    }));
    let lines = [
        spine_line("shot-b", "shot-c", ProjectionPurpose::Sequence),
        spine_line("shot-c", "shot-a", ProjectionPurpose::Sequence),
        spine_line("shot-a", "shot-b", ProjectionPurpose::Sequence),
    ];
    let measured = measured(&names.iter().map(|name| (*name, 200.0, 120.0)).collect::<Vec<_>>());
    let hints: Vec<_> = names
        .iter()
        .map(|name| {
            (
                id(*name),
                NodeLayoutHint::new(SemanticNodeRole::GenerationVideo).with_sort_key(*name),
            )
        })
        .collect();
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None, &lines)
        .unwrap()
        .with_node_hints(&hints)
        .compute()
        .unwrap();
    let positions = arrangement_points(&arrangement);
    let shot_a = positions[&id("shot-a")].y();
    let shot_b = positions[&id("shot-b")].y();
    let shot_c = positions[&id("shot-c")].y();
    assert!(shot_b < shot_c);
    assert!(shot_c < shot_a);
}

struct SpineRng(u64);

impl SpineRng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() >> 33) as usize % bound
    }
}

#[test]
fn shot_spine_random_small_graphs_never_overlap_and_are_deterministic() {
    let role_choices = [
        SemanticNodeRole::GenerationVideo,
        SemanticNodeRole::GenerationImage,
        SemanticNodeRole::Character,
        SemanticNodeRole::Location,
        SemanticNodeRole::GenerationAudio,
        SemanticNodeRole::Document,
        SemanticNodeRole::Note,
        SemanticNodeRole::Media,
    ];
    let purposes = [
        ProjectionPurpose::StructuralInput,
        ProjectionPurpose::Prompt,
        ProjectionPurpose::Sequence,
    ];
    let size_choices = [
        (120.0, 80.0),
        (180.0, 120.0),
        (240.0, 160.0),
        (320.0, 200.0),
        (90.0, 220.0),
    ];
    let mut rng = SpineRng(0x5eed_5a1e_1234_5678);
    for case in 0..36 {
        let count = 3 + rng.below(12);
        let videos = if case % 3 == 0 { 3.min(count) } else { 1 };
        let mut names = Vec::with_capacity(count);
        let mut nodes = Vec::with_capacity(count);
        let mut measured_vec = Vec::with_capacity(count);
        let mut hints = Vec::with_capacity(count);
        for index in 0..count {
            let name = format!("node-{case}-{index}");
            let x = rng.below(40) as f64 * 97.0 - 300.0;
            let y = rng.below(40) as f64 * 83.0 - 200.0;
            let (width, height) = size_choices[rng.below(size_choices.len())];
            let role = if index < videos {
                SemanticNodeRole::GenerationVideo
            } else {
                role_choices[rng.below(role_choices.len())]
            };
            nodes.push(node(&name, x, y));
            measured_vec.push((id(&name), size(width, height)));
            hints.push((id(&name), NodeLayoutHint::new(role).with_sort_key(name.clone())));
            names.push(name);
        }
        let mut lines = Vec::new();
        for _ in 0..rng.below(count * 2 + 1) {
            let source = rng.below(count);
            let target = rng.below(count);
            let purpose = purposes[rng.below(purposes.len())];
            lines.push(spine_line(&names[source], &names[target], purpose));
        }
        if case % 3 == 0 {
            lines.push(spine_line(&names[0], &names[1], ProjectionPurpose::Sequence));
            lines.push(spine_line(&names[1], &names[2], ProjectionPurpose::Sequence));
            lines.push(spine_line(&names[2], &names[0], ProjectionPurpose::Sequence));
        }
        let document = parse_document(json!({
            "openflowCanvas": true,
            "version": 3,
            "layout": {},
            "id": "layout",
            "name": "Layout",
            "nodes": nodes,
        }));
        let snap = (case % 2 == 0).then_some(8.0);
        let first = document
            .arrangement_input(
                ArrangeScope::All,
                &measured_vec,
                Some(size(1600.0, 900.0)),
                &lines,
            )
            .unwrap()
            .with_node_hints(&hints)
            .with_snap_grid(snap)
            .compute()
            .unwrap();
        let second = document
            .arrangement_input(
                ArrangeScope::All,
                &measured_vec,
                Some(size(1600.0, 900.0)),
                &lines,
            )
            .unwrap()
            .with_node_hints(&hints)
            .with_snap_grid(snap)
            .compute()
            .unwrap();
        assert_eq!(first.positions(), second.positions(), "case {case}");
        assert_eq!(first.positions().len(), count, "case {case}");
        let positions = arrangement_points(&first);
        let sizes: HashMap<_, _> = measured_vec.into_iter().collect();
        spine_assert_no_overlaps(&positions, &sizes);
        if let Some(grid) = snap {
            for position in positions.values() {
                let x = position.x() / grid;
                let y = position.y() / grid;
                assert!((x - x.round()).abs() < 1e-6, "case {case}");
                assert!((y - y.round()).abs() < 1e-6, "case {case}");
            }
        }
    }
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
        "version": 3,
        "layout": {},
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
