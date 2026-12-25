use canvas::{
    ArrangeScope, Arrangement, CanvasDocument, CanvasPatch, CanvasSessionV2, FilmShot, NodeId,
    NodeLayoutHint, ProjectionLine, ProjectionPurpose, SemanticNodeRole, Size, film_order,
};
use serde_json::{Value, json};

const CARD_WIDTH: f64 = 280.0;
const CARD_HEIGHT: f64 = 200.0;

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn card(name: &str, x: f64, y: f64, stored_width: Option<f64>) -> Value {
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

struct Board {
    document: CanvasDocument,
    hints: Vec<(NodeId, NodeLayoutHint)>,
    lines: Vec<ProjectionLine>,
}

impl Board {
    fn new(cards: Vec<(Value, SemanticNodeRole)>, lines: Vec<ProjectionLine>) -> Self {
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
        }
    }

    fn shots(cards: &[(&str, f64, f64)], sequence: &[(&str, &str)]) -> Self {
        Self::new(
            cards
                .iter()
                .map(|(name, x, y)| {
                    (card(name, *x, *y, None), SemanticNodeRole::GenerationVideo)
                })
                .collect(),
            sequence
                .iter()
                .map(|(source, target)| {
                    ProjectionLine::new(id(source), id(target), ProjectionPurpose::Sequence)
                })
                .collect(),
        )
    }

    fn arrange(&self, scope: ArrangeScope, snap: Option<f64>) -> Arrangement {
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
            .arrangement_input(scope, &measured, None, &self.lines)
            .unwrap()
            .with_node_hints(&self.hints)
            .with_snap_grid(snap)
            .compute()
            .unwrap()
    }

    fn apply(&mut self, arrangement: Arrangement) {
        let patches = arrangement.into_patches(&self.document).unwrap();
        let mut session = CanvasSessionV2::open(self.document.clone());
        session
            .apply(CanvasPatch::new(session.content_revision()).with_patches(patches))
            .unwrap();
        self.document = session.document().clone();
    }

    fn film(&self) -> Vec<String> {
        let shots = self
            .document
            .nodes()
            .iter()
            .filter(|node| {
                self.hints.iter().any(|(hinted, hint)| {
                    hinted == node.id() && hint.role() == SemanticNodeRole::GenerationVideo
                })
            })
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

struct SplitMix(u64);

impl SplitMix {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % bound as u64) as usize
    }
}

fn random_board(random: &mut SplitMix) -> Board {
    let roles = [
        SemanticNodeRole::GenerationVideo,
        SemanticNodeRole::GenerationVideo,
        SemanticNodeRole::GenerationImage,
        SemanticNodeRole::GenerationAudio,
        SemanticNodeRole::Character,
        SemanticNodeRole::Note,
    ];
    let purposes = [
        ProjectionPurpose::StructuralInput,
        ProjectionPurpose::Prompt,
        ProjectionPurpose::Sequence,
        ProjectionPurpose::Sequence,
    ];
    let count = 2 + random.below(10);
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
            ProjectionLine::new(
                id(&names[random.below(count)]),
                id(&names[random.below(count)]),
                purposes[random.below(purposes.len())],
            )
        })
        .collect();
    Board::new(cards, lines)
}

#[test]
fn arranging_the_canvas_never_changes_the_film() {
    let mut random = SplitMix(0x5eed);
    for case in 0..300 {
        let mut board = random_board(&mut random);
        let before = board.film();
        let snap = (case % 2 == 0).then_some(8.0);
        let arrangement = board.arrange(ArrangeScope::All, snap);
        assert!(!arrangement.film_order_conflict(), "case {case}");
        board.apply(arrangement);
        assert_eq!(board.film(), before, "case {case}");
    }
}

#[test]
fn arranging_the_canvas_twice_gives_identical_positions() {
    let mut random = SplitMix(0x7a11);
    for case in 0..150 {
        let mut board = random_board(&mut random);
        let snap = (case % 2 == 0).then_some(8.0);
        let first = board.arrange(ArrangeScope::All, snap);
        board.apply(first.clone());
        let second = board.arrange(ArrangeScope::All, snap);
        assert_eq!(first.positions(), second.positions(), "case {case}");
    }
}

#[test]
fn arranging_a_random_selection_keeps_the_film_or_moves_nothing() {
    let mut random = SplitMix(0xcafe);
    let mut refused = 0;
    let mut arranged = 0;
    for case in 0..300 {
        let mut board = random_board(&mut random);
        let before = board.film();
        let selection: Vec<NodeId> = board
            .hints
            .iter()
            .filter(|_| random.below(2) == 0)
            .map(|(id, _)| id.clone())
            .collect();
        let arrangement = board.arrange(ArrangeScope::SmartSelection(selection), None);
        if arrangement.film_order_conflict() {
            assert!(arrangement.positions().is_empty(), "case {case}");
            refused += 1;
        } else if !arrangement.positions().is_empty() {
            arranged += 1;
        }
        board.apply(arrangement);
        assert_eq!(board.film(), before, "case {case}");
    }
    assert!(refused > 0 && arranged > 0);
}

#[test]
fn a_selection_that_skips_a_shot_moves_nothing() {
    let board = Board::shots(&[("a", 0.0, 0.0), ("b", 400.0, 0.0), ("c", 800.0, 0.0)], &[]);
    let arrangement = board.arrange(
        ArrangeScope::SmartSelection(vec![id("a"), id("c")]),
        Some(8.0),
    );
    assert!(arrangement.film_order_conflict());
    assert!(arrangement.into_patches(&board.document).unwrap().is_empty());
}

#[test]
fn neighbouring_shots_are_arranged_as_a_selection() {
    let mut board = Board::shots(&[("a", 0.0, 0.0), ("b", 400.0, 0.0), ("c", 800.0, 0.0)], &[]);
    let arrangement = board.arrange(
        ArrangeScope::SmartSelection(vec![id("a"), id("b")]),
        Some(8.0),
    );
    assert!(!arrangement.film_order_conflict());
    board.apply(arrangement);
    assert_eq!(board.film(), ["a", "b", "c"]);
    let left = |name: &str| board.document.node(&id(name)).unwrap().position().x();
    assert_eq!(left("a"), left("b"));
}

#[test]
fn a_selected_column_grows_upwards_when_growing_down_would_pass_the_next_shot() {
    let mut board = Board::shots(
        &[
            ("a", 0.0, -1000.0),
            ("b", 0.0, 210.0),
            ("c", 0.0, 420.0),
            ("d", 0.0, 480.0),
        ],
        &[],
    );
    let arrangement = board.arrange(ArrangeScope::SmartSelection(vec![id("b"), id("c")]), None);
    assert!(!arrangement.film_order_conflict());
    board.apply(arrangement);
    assert_eq!(board.film(), ["a", "b", "c", "d"]);
    let top = |name: &str| board.document.node(&id(name)).unwrap().position().y();
    assert_eq!(top("c"), 420.0);
    assert!(top("b") < 210.0);
}

#[test]
fn manual_modes_keep_the_film_order_of_a_video_selection() {
    let names = ["a", "b", "c", "d", "e"];
    let row = names.map(|name| (name, (name.as_bytes()[0] - b'a') as f64 * 400.0, 0.0));
    let column = names.map(|name| (name, 0.0, (name.as_bytes()[0] - b'a') as f64 * 300.0));
    for cards in [row, column] {
        for scope in [
            ArrangeScope::Horizontal,
            ArrangeScope::Vertical,
            ArrangeScope::Grid,
        ] {
            let mut board = Board::shots(&cards, &[("a", "d")]);
            assert_eq!(board.film(), ["a", "d", "b", "c", "e"]);
            let arrangement = board.arrange(scope(names.map(id).to_vec()), Some(8.0));
            board.apply(arrangement);
            assert_eq!(board.film(), ["a", "d", "b", "c", "e"]);
            board.lines.clear();
            assert_eq!(board.film(), ["a", "d", "b", "c", "e"]);
        }
    }
}
