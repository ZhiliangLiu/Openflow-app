use std::collections::BTreeMap;

use canvas::{
    ArrangeScope, Arrangement, CanvasDocument, CanvasPatch, CanvasSessionV2, FilmShot, NodeId,
    NodeLayoutHint, ProjectionLine, ProjectionPurpose, SemanticNodeRole, Size, film_order,
};
use serde_json::{Value, json};

const CARD_WIDTH: f64 = 280.0;
const CARD_HEIGHT: f64 = 200.0;

pub fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

pub fn card(name: &str, x: f64, y: f64, stored_width: Option<f64>) -> Value {
    let mut value = json!({
        "id": name,
        "type": "note",
        "position": {"x": x, "y": y},
        "data": {"text": name}
    });
    if let Some(width) = stored_width {
        value["size"] = json!({"width": width, "height": CARD_HEIGHT});
    }
    value
}

pub fn link(source: &str, target: &str, purpose: ProjectionPurpose) -> ProjectionLine {
    ProjectionLine::new(id(source), id(target), purpose)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rectangle {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Rectangle {
    pub fn right(self) -> f64 {
        self.left + self.width
    }

    pub fn bottom(self) -> f64 {
        self.top + self.height
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.left < other.right()
            && other.left < self.right()
            && self.top < other.bottom()
            && other.top < self.bottom()
    }
}

pub fn assert_no_overlaps(rectangles: &BTreeMap<String, Rectangle>, label: &str) {
    for (first_name, first) in rectangles {
        for (second_name, second) in rectangles {
            assert!(
                first_name >= second_name || !first.overlaps(*second),
                "{label}: {first_name} overlaps {second_name}"
            );
        }
    }
}

pub struct Board {
    pub document: CanvasDocument,
    pub hints: Vec<(NodeId, NodeLayoutHint)>,
    pub lines: Vec<ProjectionLine>,
    pub reference_links: Vec<(NodeId, NodeId)>,
}

impl Board {
    pub fn new(cards: Vec<(Value, SemanticNodeRole)>, lines: Vec<ProjectionLine>) -> Self {
        let hints = cards
            .iter()
            .map(|(card, role)| {
                let name = card["id"].as_str().unwrap();
                (id(name), NodeLayoutHint::new(*role).with_sort_key(name))
            })
            .collect();
        let nodes: Vec<Value> = cards.into_iter().map(|(card, _)| card).collect();
        let document = json!({
            "openflowCanvas": true,
            "version": 3,
            "layout": {},
            "id": "layout",
            "name": "Layout",
            "nodes": nodes
        });
        Self {
            document: CanvasDocument::parse(&serde_json::to_vec(&document).unwrap()).unwrap(),
            hints,
            lines,
            reference_links: Vec::new(),
        }
    }

    pub fn in_a_row(cards: &[(&str, SemanticNodeRole)], lines: Vec<ProjectionLine>) -> Self {
        let cards = cards
            .iter()
            .enumerate()
            .map(|(index, (name, role))| (card(name, index as f64 * 400.0, 0.0, None), *role))
            .collect();
        Self::new(cards, lines)
    }

    pub fn role(&self, node: &NodeId) -> SemanticNodeRole {
        self.hints
            .iter()
            .find(|(hinted, _)| hinted == node)
            .unwrap()
            .1
            .role()
    }

    pub fn arrange(&self, scope: ArrangeScope, snap: Option<f64>) -> Arrangement {
        let measured: Vec<(NodeId, Size)> = self
            .document
            .nodes()
            .iter()
            .map(|node| {
                let size = node
                    .size()
                    .unwrap_or_else(|| Size::new(CARD_WIDTH, CARD_HEIGHT).unwrap());
                (node.id().clone(), size)
            })
            .collect();
        self.document
            .arrangement_input(scope, &measured, &self.lines)
            .unwrap()
            .with_node_hints(&self.hints)
            .with_reference_links(self.reference_links.clone())
            .with_snap_grid(snap)
            .compute()
            .unwrap()
    }

    pub fn apply(&mut self, arrangement: Arrangement) {
        let patches = arrangement.into_patches(&self.document).unwrap();
        let mut session = CanvasSessionV2::open(self.document.clone());
        session
            .apply(CanvasPatch::new(session.content_revision()).with_patches(patches))
            .unwrap();
        self.document = session.document().clone();
    }

    pub fn arrange_all(&mut self) -> BTreeMap<String, Rectangle> {
        self.apply(self.arrange(ArrangeScope::All, None));
        self.rectangles()
    }

    pub fn rectangles(&self) -> BTreeMap<String, Rectangle> {
        self.document
            .nodes()
            .iter()
            .map(|node| {
                let rectangle = Rectangle {
                    left: node.position().x(),
                    top: node.position().y(),
                    width: node.size().map_or(CARD_WIDTH, |size| size.width()),
                    height: node.size().map_or(CARD_HEIGHT, |size| size.height()),
                };
                (node.id().as_str().to_owned(), rectangle)
            })
            .collect()
    }

    pub fn film(&self) -> Vec<String> {
        let shots = self
            .document
            .nodes()
            .iter()
            .filter(|node| self.role(node.id()) == SemanticNodeRole::GenerationVideo)
            .map(|node| FilmShot::new(node.id().clone(), node.position(), node.size()))
            .collect();
        let sequence: Vec<(NodeId, NodeId)> = self
            .lines
            .iter()
            .filter(|line| line.purpose() == ProjectionPurpose::Sequence)
            .map(|line| (line.source().clone(), line.target().clone()))
            .collect();
        film_order(shots, &sequence)
            .into_iter()
            .map(|id| id.as_str().to_owned())
            .collect()
    }
}

pub struct SplitMix(pub u64);

impl SplitMix {
    pub fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % bound as u64) as usize
    }
}

pub fn random_board(random: &mut SplitMix) -> Board {
    let roles = [
        SemanticNodeRole::GenerationVideo,
        SemanticNodeRole::GenerationVideo,
        SemanticNodeRole::GenerationImage,
        SemanticNodeRole::GenerationImage,
        SemanticNodeRole::Media,
        SemanticNodeRole::MediaAudio,
        SemanticNodeRole::GenerationAudio,
        SemanticNodeRole::Character,
        SemanticNodeRole::Location,
        SemanticNodeRole::Note,
    ];
    let purposes = [
        ProjectionPurpose::FirstFrame,
        ProjectionPurpose::StructuralInput,
        ProjectionPurpose::Prompt,
        ProjectionPurpose::Sequence,
        ProjectionPurpose::Sequence,
    ];
    let count = 2 + random.below(12);
    let names: Vec<String> = (0..count).map(|index| format!("card-{index}")).collect();
    let cards = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let x = random.below(24) as f64 * 70.0 - 400.0;
            let y = random.below(12) as f64 * 90.0 - 200.0;
            let width = (random.below(4) == 0).then(|| 120.0 + random.below(6) as f64 * 100.0);
            let role = if index == 0 {
                SemanticNodeRole::GenerationVideo
            } else {
                roles[random.below(roles.len())]
            };
            (card(name, x, y, width), role)
        })
        .collect();
    let lines = (0..random.below(count * 2))
        .map(|_| {
            link(
                &names[random.below(count)],
                &names[random.below(count)],
                purposes[random.below(purposes.len())],
            )
        })
        .collect();
    let mut board = Board::new(cards, lines);
    board.reference_links = (0..random.below(count))
        .map(|_| {
            let reference = id(&format!("rail:{}", random.below(3)));
            (reference, id(&names[random.below(count)]))
        })
        .collect();
    board
}
