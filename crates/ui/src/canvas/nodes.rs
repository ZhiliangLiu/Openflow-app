pub mod basic;
pub mod generation;
pub mod media_nodes;
pub mod scene_nodes;
pub mod semantic;
pub mod truman_map;

use theme::Category;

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
    pub fn label_key(self) -> &'static str {
        match self {
            NodeKind::Text => "node.type.text",
            NodeKind::Llm => "node.type.llm",
            NodeKind::Image => "node.type.image",
            NodeKind::Video => "node.type.video",
            NodeKind::Audio => "node.type.audio",
            NodeKind::Scene => "node.type.scene",
            NodeKind::Group => "node.type.group",
            NodeKind::Other => "node.type.other",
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

pub fn is_generation_node(node_type: &str) -> bool {
    let node_type = node_type.to_ascii_lowercase();
    node_type.contains("generation")
}

pub fn typed_port_category(kind: NodeKind) -> Option<Category> {
    match kind {
        NodeKind::Text | NodeKind::Llm => Some(Category::Text),
        NodeKind::Image => Some(Category::Image),
        NodeKind::Video => Some(Category::Video),
        NodeKind::Audio => Some(Category::Audio),
        NodeKind::Scene | NodeKind::Group | NodeKind::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{NodeKind, classify_node, is_generation_node, typed_port_category};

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

    #[test]
    fn generation_nodes_are_case_insensitive() {
        assert!(is_generation_node("remote-imageGenerationNode"));
        assert!(is_generation_node("REMOTE-VIDEOGENERATIONNODE"));
        assert!(is_generation_node("audio-generation"));
        assert!(!is_generation_node("remote-videoNode"));
    }

    #[test]
    fn typed_ports_carry_known_categories() {
        assert_eq!(
            typed_port_category(NodeKind::Text),
            Some(theme::Category::Text)
        );
        assert_eq!(
            typed_port_category(NodeKind::Image),
            Some(theme::Category::Image)
        );
        assert_eq!(typed_port_category(NodeKind::Other), None);
    }
}
