pub mod basic;
pub mod generation;
pub mod media_nodes;
pub mod scene_nodes;
pub mod truman_map;

use gpui_kit::*;

use crate::canvas::projection::{NodeViewModel, ZoomTier};

pub fn render_node_body(
    node_type: &str,
    view: &NodeViewModel,
    tier: ZoomTier,
    cx: &mut App,
) -> AnyElement {
    if node_type.contains("imageGeneration")
        || node_type.contains("videoGeneration")
        || node_type.contains("audioGeneration")
    {
        return generation::render(view, tier, cx);
    }
    if node_type.contains("video") || node_type.contains("audio") || node_type.contains("frame") {
        return media_nodes::render(view, tier, cx);
    }
    if node_type.contains("truman") {
        return truman_map::render(view, tier, cx);
    }
    if node_type.contains("scene") || node_type.contains("panorama") {
        return scene_nodes::render(view, tier, cx);
    }
    basic::render(node_type, view, tier, cx)
}
