use ui::bench_fixtures::build_dense_canvas_fixture;
use ui::canvas::projection::{CanvasProjection, ReferenceIndex, ZoomTier};

#[test]
fn zoom_tiers_match_budget() {
    assert_eq!(CanvasProjection::zoom_tier(1.0), ZoomTier::Full);
    assert_eq!(CanvasProjection::zoom_tier(0.4), ZoomTier::SimplifiedCard);
    assert_eq!(CanvasProjection::zoom_tier(0.2), ZoomTier::ColorBlock);
}

#[test]
fn reference_index_orders_references() {
    let document = build_dense_canvas_fixture(100, 200, 0.1);
    let index = ReferenceIndex::rebuild(&document);
    let node = document.nodes().first().expect("node");
    let references = index.ordered_references(node.id());
    let related = index.related_nodes(node.id());
    assert!(references.len() <= related.len());
    assert!(index.related_edges(node.id()).count() <= 400);
}
