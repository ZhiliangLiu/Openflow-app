pub mod basic;
pub mod generation;
pub mod media_nodes;
pub mod scene_nodes;
pub mod truman_map;

use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::canvas::projection::{NodeViewModel, ZoomTier};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Text,
    Llm,
    Image,
    Video,
    Audio,
    Scene,
    Group,
    Other,
}

impl NodeKind {
    pub fn icon(self) -> IconName {
        match self {
            NodeKind::Text => IconName::FileText,
            NodeKind::Llm => IconName::Bot,
            NodeKind::Image => IconName::Image,
            NodeKind::Video => IconName::Play,
            NodeKind::Audio => IconName::Mic,
            NodeKind::Scene => IconName::Box,
            NodeKind::Group => IconName::Frame,
            NodeKind::Other => IconName::File,
        }
    }

    pub fn label_key(self) -> Option<&'static str> {
        match self {
            NodeKind::Text => Some("node.type.text"),
            NodeKind::Llm => Some("node.type.llm"),
            NodeKind::Image => Some("node.type.image"),
            NodeKind::Video => Some("node.type.video"),
            NodeKind::Audio => Some("node.type.audio"),
            NodeKind::Scene => Some("node.type.scene"),
            NodeKind::Group => Some("node.type.group"),
            NodeKind::Other => None,
        }
    }
}

pub fn classify_node(node_type: &str) -> NodeKind {
    let node_type = node_type.to_ascii_lowercase();
    if node_type.contains("group") {
        NodeKind::Group
    } else if node_type.contains("truman")
        || node_type.contains("scene")
        || node_type.contains("panorama")
    {
        NodeKind::Scene
    } else if node_type.contains("llm")
        || node_type.contains("chat")
        || node_type.contains("language")
    {
        NodeKind::Llm
    } else if node_type.contains("image") {
        NodeKind::Image
    } else if node_type.contains("video") || node_type.contains("frame") {
        NodeKind::Video
    } else if node_type.contains("audio") || node_type.contains("speech") {
        NodeKind::Audio
    } else if node_type.contains("text") {
        NodeKind::Text
    } else {
        NodeKind::Other
    }
}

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

#[cfg(test)]
mod tests {
    use super::{NodeKind, classify_node};

    #[test]
    fn node_types_map_to_their_kind() {
        assert_eq!(classify_node("remote-textNode"), NodeKind::Text);
        assert_eq!(classify_node("remote-llmNode"), NodeKind::Llm);
        assert_eq!(classify_node("remote-imageNode"), NodeKind::Image);
        assert_eq!(classify_node("remote-imageGenerationNode"), NodeKind::Image);
        assert_eq!(classify_node("remote-videoNode"), NodeKind::Video);
        assert_eq!(classify_node("remote-frameAnalysisNode"), NodeKind::Video);
        assert_eq!(classify_node("remote-audioNode"), NodeKind::Audio);
        assert_eq!(classify_node("remote-trumanMap"), NodeKind::Scene);
        assert_eq!(classify_node("canvasGroup"), NodeKind::Group);
        assert_eq!(classify_node("plugin-node"), NodeKind::Other);
    }
}
