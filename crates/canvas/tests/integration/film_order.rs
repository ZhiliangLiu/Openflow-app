use canvas::{ArrangeScope, NodeId, ProjectionPurpose, SemanticNodeRole};

use crate::support::{Board, SplitMix, card, id, link, random_board};

fn shots(cards: &[(&str, f64, f64)], sequence: &[(&str, &str)]) -> Board {
    Board::new(
        cards
            .iter()
            .map(|(name, x, y)| {
                (
                    card(name, *x, *y, None),
                    SemanticNodeRole::GenerationVideo,
                )
            })
            .collect(),
        sequence
            .iter()
            .map(|(source, target)| link(source, target, ProjectionPurpose::Sequence))
            .collect(),
    )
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
fn a_sequence_cycle_keeps_the_film_when_arranged() {
    let mut board = shots(
        &[("a", 0.0, 50.0), ("b", 100.0, 0.0), ("c", 200.0, 100.0)],
        &[("b", "c"), ("c", "a"), ("a", "b")],
    );
    let before = board.film();
    let rectangles = board.arrange_all();
    assert_eq!(board.film(), before);
    assert_eq!(before, ["b", "c", "a"]);
    assert!(rectangles["b"].top < rectangles["c"].top);
    assert!(rectangles["c"].top < rectangles["a"].top);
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
    let board = shots(&[("a", 0.0, 0.0), ("b", 400.0, 0.0), ("c", 800.0, 0.0)], &[]);
    let arrangement = board.arrange(
        ArrangeScope::SmartSelection(vec![id("a"), id("c")]),
        Some(8.0),
    );
    assert!(arrangement.film_order_conflict());
    assert!(arrangement.into_patches(&board.document).unwrap().is_empty());
}

#[test]
fn neighbouring_shots_are_arranged_as_a_selection() {
    let mut board = shots(&[("a", 0.0, 0.0), ("b", 400.0, 0.0), ("c", 800.0, 0.0)], &[]);
    let arrangement = board.arrange(
        ArrangeScope::SmartSelection(vec![id("a"), id("b")]),
        Some(8.0),
    );
    assert!(!arrangement.film_order_conflict());
    board.apply(arrangement);
    assert_eq!(board.film(), ["a", "b", "c"]);
    let rectangles = board.rectangles();
    assert_eq!(rectangles["a"].left, rectangles["b"].left);
}

#[test]
fn a_selected_column_grows_upwards_when_growing_down_would_pass_the_next_shot() {
    let mut board = shots(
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
    let rectangles = board.rectangles();
    assert_eq!(rectangles["c"].top, 420.0);
    assert!(rectangles["b"].top < 210.0);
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
            let mut board = shots(&cards, &[("a", "d")]);
            assert_eq!(board.film(), ["a", "d", "b", "c", "e"]);
            let arrangement = board.arrange(scope(names.map(id).to_vec()), Some(8.0));
            board.apply(arrangement);
            assert_eq!(board.film(), ["a", "d", "b", "c", "e"]);
            board.lines.clear();
            assert_eq!(board.film(), ["a", "d", "b", "c", "e"]);
        }
    }
}
