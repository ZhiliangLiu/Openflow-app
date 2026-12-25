use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use canvas::{
    ArrangeScope, CanvasDocument, CanvasError, CanvasPatch, CanvasSessionV2, NodeId, Point,
    ProjectionLine, ProjectionPurpose, SemanticNodeRole, Size, ViewPatch,
};
use serde_json::Value;

use crate::support::{
    Board, Rectangle, SplitMix, assert_no_overlaps, card, id, link, random_board,
};

const VIDEO: SemanticNodeRole = SemanticNodeRole::GenerationVideo;
const IMAGE: SemanticNodeRole = SemanticNodeRole::GenerationImage;

fn size(width: f64, height: f64) -> Size {
    Size::new(width, height).unwrap()
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x, y).unwrap()
}

fn episode_cards() -> Vec<(Value, SemanticNodeRole)> {
    [
        ("shot-1", VIDEO),
        ("shot-2", VIDEO),
        ("shot-3", VIDEO),
        ("shot-4", VIDEO),
        ("key-1", IMAGE),
        ("key-2", IMAGE),
        ("bridge-3", IMAGE),
        ("board", SemanticNodeRole::Media),
        ("hero", SemanticNodeRole::Character),
        ("inn", SemanticNodeRole::Location),
        ("score", SemanticNodeRole::MediaAudio),
        ("voice", SemanticNodeRole::GenerationAudio),
        ("idea", SemanticNodeRole::Note),
        ("spare", IMAGE),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (name, role))| (card(name, index as f64 * 400.0, 0.0, None), role))
    .collect()
}

fn episode_links() -> Vec<ProjectionLine> {
    let mut links = vec![
        link("shot-1", "shot-2", ProjectionPurpose::Sequence),
        link("shot-3", "shot-4", ProjectionPurpose::Sequence),
        link("key-1", "shot-1", ProjectionPurpose::FirstFrame),
        link("key-2", "shot-2", ProjectionPurpose::FirstFrame),
        link("shot-2", "bridge-3", ProjectionPurpose::StructuralInput),
        link("bridge-3", "shot-3", ProjectionPurpose::FirstFrame),
        link("board", "shot-3", ProjectionPurpose::StructuralInput),
        link("board", "shot-4", ProjectionPurpose::StructuralInput),
        link("inn", "shot-3", ProjectionPurpose::Prompt),
        link("inn", "shot-4", ProjectionPurpose::Prompt),
        link("score", "shot-2", ProjectionPurpose::StructuralInput),
        link("voice", "shot-2", ProjectionPurpose::StructuralInput),
    ];
    for shot in ["shot-1", "shot-2", "shot-3", "shot-4"] {
        links.push(link("hero", shot, ProjectionPurpose::Prompt));
    }
    links
}

fn horizontal_range(
    rectangles: &BTreeMap<String, Rectangle>,
    names: &[&str],
) -> (f64, f64) {
    names.iter().map(|name| rectangles[*name]).fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(left, right), rectangle| (left.min(rectangle.left), right.max(rectangle.right())),
    )
}

#[test]
fn selection_layout_leaves_unselected_nodes_untouched() {
    let board = Board::new(
        vec![
            (card("a", 0.0, 0.0, None), SemanticNodeRole::Note),
            (card("b", 0.0, 100.0, None), SemanticNodeRole::Note),
            (card("c", 500.0, 500.0, None), SemanticNodeRole::Note),
        ],
        Vec::new(),
    );
    let arrangement = board.arrange(ArrangeScope::Horizontal(vec![id("a"), id("b")]), None);
    assert_eq!(
        arrangement.positions(),
        [(id("a"), point(0.0, 0.0)), (id("b"), point(360.0, 0.0))]
    );
}

#[test]
fn layout_fixture_is_usable() {
    let fixture: Value =
        serde_json::from_slice(include_bytes!("../fixtures/legacy-layout.json")).unwrap();
    let document =
        CanvasDocument::parse(&serde_json::to_vec(&fixture["document"]).unwrap()).unwrap();
    let lines: Vec<ProjectionLine> = fixture["projectionLines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            link(
                line["source"].as_str().unwrap(),
                line["target"].as_str().unwrap(),
                ProjectionPurpose::StructuralInput,
            )
        })
        .collect();
    let measured: Vec<(NodeId, Size)> = fixture["measured"]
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
        .collect();
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, &lines)
        .unwrap()
        .compute()
        .unwrap();
    assert_eq!(arrangement.positions().len(), measured.len());
}

#[test]
fn layout_refuses_missing_dimensions() {
    let board = Board::in_a_row(
        &[("a", SemanticNodeRole::Note), ("b", SemanticNodeRole::Note)],
        Vec::new(),
    );
    let measured = [(id("a"), size(100.0, 50.0))];
    assert!(matches!(
        board
            .document
            .arrangement_input(ArrangeScope::All, &measured, &[]),
        Err(CanvasError::MissingDimensions)
    ));
    assert!(matches!(
        board.document.arrangement_input(
            ArrangeScope::SmartSelection(vec![id("a"), id("b")]),
            &measured,
            &[]
        ),
        Err(CanvasError::MissingDimensions)
    ));
}

#[test]
fn a_smart_selection_of_one_card_moves_nothing_and_needs_no_dimensions() {
    let board = Board::in_a_row(&[("a", SemanticNodeRole::Note)], Vec::new());
    let arrangement = board
        .document
        .arrangement_input(ArrangeScope::SmartSelection(vec![id("a")]), &[], &[])
        .unwrap()
        .compute()
        .unwrap();
    assert!(arrangement.positions().is_empty());
    assert!(!arrangement.film_order_conflict());
}

#[test]
fn stale_layout_cannot_be_applied() {
    let board = Board::in_a_row(
        &[("a", VIDEO), ("b", VIDEO)],
        Vec::new(),
    );
    let arrangement = board.arrange(ArrangeScope::All, None);
    let mut session = CanvasSessionV2::open(board.document);
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::MoveNode {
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

#[test]
fn zones_read_references_images_videos_audio_with_unconnected_cards_below() {
    let mut board = Board::new(episode_cards(), episode_links());
    let film = board.film();
    let rectangles = board.arrange_all();
    assert_no_overlaps(&rectangles, "episode");
    assert_eq!(board.film(), film);

    let references = horizontal_range(&rectangles, &["hero", "inn"]);
    let images = horizontal_range(&rectangles, &["key-1", "key-2", "bridge-3", "board"]);
    let videos = horizontal_range(&rectangles, &["shot-1", "shot-2", "shot-3", "shot-4"]);
    let audio = horizontal_range(&rectangles, &["score", "voice"]);
    assert_eq!(references.1 + 160.0, images.0);
    assert_eq!(images.1 + 160.0, videos.0);
    assert_eq!(videos.1 + 160.0, audio.0);
    assert_eq!(videos.1 - videos.0, 280.0);
    assert_eq!(rectangles["shot-1"].left, 0.0);
    assert_eq!(rectangles["shot-1"].top, 0.0);

    let top = |name: &str| rectangles[name].top;
    assert_eq!(top("key-1"), top("shot-1"));
    assert_eq!(top("bridge-3"), top("shot-3"));
    assert_eq!(top("hero"), top("shot-2"));
    assert_eq!(top("board"), top("shot-3"));
    assert!(rectangles["board"].right() < rectangles["bridge-3"].left);
    assert_eq!(top("score"), top("shot-2"));
    assert_eq!(top("voice"), rectangles["score"].bottom() + 32.0);

    let lowest = ["shot-4", "hero", "inn", "voice", "board"]
        .iter()
        .map(|name| rectangles[*name].bottom())
        .fold(0.0, f64::max);
    assert!(top("spare") > lowest);
    assert!(top("idea") > rectangles["spare"].bottom());
    assert_eq!(rectangles["spare"].left, references.0);
}

#[test]
fn groups_of_linked_shots_are_further_apart() {
    let rectangles = Board::in_a_row(
        &[
            ("shot-1", VIDEO),
            ("shot-2", VIDEO),
            ("shot-3", VIDEO),
            ("shot-4", VIDEO),
            ("bridge", IMAGE),
        ],
        vec![
            link("shot-1", "shot-2", ProjectionPurpose::Sequence),
            link("shot-3", "bridge", ProjectionPurpose::StructuralInput),
            link("bridge", "shot-4", ProjectionPurpose::FirstFrame),
        ],
    )
    .arrange_all();
    let gap = |upper: &str, lower: &str| rectangles[lower].top - rectangles[upper].bottom();
    assert_eq!(gap("shot-1", "shot-2"), 96.0);
    assert_eq!(gap("shot-2", "shot-3"), 192.0);
    assert_eq!(gap("shot-3", "shot-4"), 96.0);
}

#[test]
fn a_row_stacks_its_images_by_role_then_natural_title() {
    let rectangles = Board::in_a_row(
        &[
            ("shot-1", VIDEO),
            ("shot-2", VIDEO),
            ("prompt", IMAGE),
            ("reference-10", IMAGE),
            ("reference-2", IMAGE),
            ("last", IMAGE),
            ("start", IMAGE),
            ("sketch", IMAGE),
        ],
        vec![
            link("prompt", "shot-1", ProjectionPurpose::Prompt),
            link("reference-10", "shot-1", ProjectionPurpose::StructuralInput),
            link("reference-2", "shot-1", ProjectionPurpose::StructuralInput),
            link("last", "shot-1", ProjectionPurpose::LastFrame),
            link("start", "shot-1", ProjectionPurpose::FirstFrame),
            link("sketch", "start", ProjectionPurpose::StructuralInput),
        ],
    )
    .arrange_all();
    let stack = ["start", "last", "reference-2", "reference-10", "prompt"];
    for pair in stack.windows(2) {
        let (upper, lower) = (rectangles[pair[0]], rectangles[pair[1]]);
        assert_eq!(upper.left, lower.left);
        assert_eq!(upper.bottom() + 32.0, lower.top);
    }
    assert_eq!(rectangles["start"].top, rectangles["shot-1"].top);
    assert_eq!(rectangles["sketch"].top, rectangles["start"].top);
    assert!(rectangles["sketch"].right() < rectangles["start"].left);
    assert!(rectangles["shot-2"].top > rectangles["prompt"].bottom());
}

#[test]
fn references_sort_by_type_then_median_row_then_natural_title() {
    let rectangles = Board::in_a_row(
        &[
            ("shot-1", VIDEO),
            ("shot-2", VIDEO),
            ("cook-10", SemanticNodeRole::Character),
            ("cook-2", SemanticNodeRole::Character),
            ("actor", SemanticNodeRole::Character),
            ("inn", SemanticNodeRole::Location),
        ],
        vec![
            link("cook-10", "shot-1", ProjectionPurpose::Prompt),
            link("cook-2", "shot-1", ProjectionPurpose::Prompt),
            link("actor", "shot-2", ProjectionPurpose::Prompt),
            link("inn", "shot-1", ProjectionPurpose::Prompt),
        ],
    )
    .arrange_all();
    let order = ["cook-2", "cook-10", "actor", "inn"];
    for pair in order.windows(2) {
        assert!(rectangles[pair[0]].top < rectangles[pair[1]].top);
        assert_eq!(rectangles[pair[0]].left, rectangles[pair[1]].left);
    }
    assert_eq!(rectangles["cook-2"].top, rectangles["shot-1"].top);
    assert_eq!(rectangles["inn"].right() + 160.0, rectangles["shot-1"].left);
}

#[test]
fn adding_one_image_to_a_shot_moves_only_that_row_and_the_cards_below() {
    let before = Board::new(episode_cards(), episode_links()).arrange_all();
    let mut cards = episode_cards();
    cards.push((card("key-2b", 9000.0, 700.0, None), IMAGE));
    let mut links = episode_links();
    links.push(link("key-2b", "shot-2", ProjectionPurpose::StructuralInput));
    let mut board = Board::new(cards, links);
    let film = board.film();
    let after = board.arrange_all();
    assert_eq!(board.film(), film);
    assert_no_overlaps(&after, "added image");
    assert!(after["shot-3"].top > before["shot-3"].top);
    for (name, old) in &before {
        let new = after[name];
        assert_eq!(new.left, old.left, "{name}");
        assert!(new.top >= old.top, "{name}");
        assert!(
            new.top == old.top || old.top > before["shot-2"].top,
            "{name} moved above the row"
        );
    }
}

#[test]
fn an_image_linked_only_to_a_rail_entity_sits_beside_the_shots_that_use_the_entity() {
    let mut board = Board::in_a_row(
        &[
            ("shot-1", VIDEO),
            ("shot-2", VIDEO),
            ("shot-3", VIDEO),
            ("key-2", IMAGE),
            ("portrait", IMAGE),
            ("prop", IMAGE),
            ("spare", IMAGE),
        ],
        vec![link("key-2", "shot-2", ProjectionPurpose::FirstFrame)],
    );
    board.reference_links = [
        ("rail:hero", "portrait"),
        ("rail:hero", "shot-1"),
        ("rail:hero", "key-2"),
        ("rail:hero", "shot-3"),
        ("rail:lamp", "prop"),
    ]
    .map(|(reference, user)| (id(reference), id(user)))
    .to_vec();
    let rectangles = board.arrange_all();
    assert_no_overlaps(&rectangles, "rail images");
    assert_eq!(rectangles["portrait"].top, rectangles["shot-2"].top);
    assert!(rectangles["portrait"].right() < rectangles["key-2"].left);
    assert_eq!(rectangles["prop"].left, rectangles["key-2"].left);
    assert!(rectangles["prop"].top > rectangles["shot-3"].bottom());
    assert!(rectangles["spare"].top > rectangles["prop"].bottom());
}

#[test]
fn a_row_with_many_images_wraps_them_into_a_column_to_the_left() {
    let names: Vec<String> = (1..=8).map(|index| format!("take-{index}")).collect();
    let mut cards = vec![("shot-1", VIDEO), ("shot-2", VIDEO)];
    cards.extend(names.iter().map(|name| (name.as_str(), IMAGE)));
    let lines = names
        .iter()
        .map(|name| link(name, "shot-1", ProjectionPurpose::StructuralInput))
        .collect();
    let rectangles = Board::in_a_row(&cards, lines).arrange_all();
    assert_no_overlaps(&rectangles, "wrapped images");
    assert_eq!(rectangles["take-1"].left, rectangles["take-6"].left);
    assert_eq!(rectangles["take-7"].top, rectangles["shot-1"].top);
    assert_eq!(rectangles["take-7"].left, rectangles["take-8"].left);
    assert_eq!(rectangles["take-7"].right() + 96.0, rectangles["take-1"].left);
    assert_eq!(
        rectangles["shot-2"].top,
        rectangles["take-6"].bottom() + 192.0
    );
}

#[test]
fn document_order_does_not_change_the_arrangement() {
    let mut random = SplitMix(0x0dd);
    for case in 0..100 {
        let mut board = random_board(&mut random);
        let mut value: Value =
            serde_json::from_slice(&board.document.to_bytes().unwrap()).unwrap();
        value["nodes"].as_array_mut().unwrap().reverse();
        let mut reversed = Board {
            document: CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap(),
            hints: board.hints.iter().rev().cloned().collect(),
            lines: board.lines.iter().rev().cloned().collect(),
            reference_links: board.reference_links.iter().rev().cloned().collect(),
        };
        assert_eq!(board.arrange_all(), reversed.arrange_all(), "case {case}");
    }
}

#[test]
fn a_canvas_without_videos_keeps_its_top_left_and_uses_the_same_zones() {
    let mut board = Board::new(
        vec![
            (card("final", -50.0, 900.0, None), IMAGE),
            (card("sketch", 700.0, 30.0, None), IMAGE),
            (card("hero", 200.0, 300.0, None), SemanticNodeRole::Character),
            (card("spare", 0.0, 500.0, None), IMAGE),
        ],
        vec![
            link("sketch", "final", ProjectionPurpose::StructuralInput),
            link("hero", "sketch", ProjectionPurpose::Prompt),
        ],
    );
    let rectangles = board.arrange_all();
    assert_no_overlaps(&rectangles, "no videos");
    assert_eq!(rectangles["hero"].left, -50.0);
    assert_eq!(rectangles["hero"].top, 30.0);
    assert_eq!(rectangles["hero"].right() + 160.0, rectangles["sketch"].left);
    assert_eq!(rectangles["sketch"].right() + 96.0, rectangles["final"].left);
    assert_eq!(rectangles["sketch"].top, rectangles["final"].top);
    assert!(rectangles["spare"].top > rectangles["final"].bottom());
}

#[test]
fn unconnected_cards_group_by_type_and_wrap_at_a_constant_width() {
    let names = ["take-1", "take-2", "take-3", "take-4", "take-5", "take-10"];
    let mut cards: Vec<(&str, SemanticNodeRole)> =
        names.iter().rev().map(|name| (*name, IMAGE)).collect();
    cards.push(("memo", SemanticNodeRole::Note));
    let rectangles = Board::in_a_row(&cards, Vec::new()).arrange_all();
    let first_line = &names[..4];
    for pair in first_line.windows(2) {
        assert_eq!(rectangles[pair[0]].top, rectangles[pair[1]].top);
        assert!(rectangles[pair[0]].right() < rectangles[pair[1]].left);
    }
    assert!(rectangles["take-5"].top > rectangles["take-4"].bottom());
    assert_eq!(rectangles["take-5"].top, rectangles["take-10"].top);
    assert!(rectangles["memo"].top > rectangles["take-10"].bottom());
}

#[test]
fn a_smart_selection_moves_only_the_selected_cards_and_keeps_the_video_anchor() {
    let mut board = Board::new(
        vec![
            (card("shot-a", 40.0, 30.0, None), VIDEO),
            (card("shot-b", 400.0, 140.0, None), VIDEO),
            (card("bridge", 100.0, 600.0, None), IMAGE),
            (card("hero", 300.0, 500.0, None), SemanticNodeRole::Character),
            (card("outside", 1700.0, 400.0, None), SemanticNodeRole::Note),
        ],
        vec![
            link("shot-a", "shot-b", ProjectionPurpose::Sequence),
            link("shot-a", "bridge", ProjectionPurpose::StructuralInput),
            link("bridge", "shot-b", ProjectionPurpose::FirstFrame),
            link("hero", "shot-a", ProjectionPurpose::Prompt),
        ],
    );
    let selection = ["shot-a", "shot-b", "bridge", "hero"].map(id).to_vec();
    let arrangement = board.arrange(ArrangeScope::SmartSelection(selection), None);
    assert_eq!(arrangement.positions().len(), 4);
    board.apply(arrangement);
    let rectangles = board.rectangles();
    assert_eq!((rectangles["shot-a"].left, rectangles["shot-a"].top), (40.0, 30.0));
    assert_eq!(rectangles["shot-b"].left, 40.0);
    assert_eq!(rectangles["bridge"].top, rectangles["shot-b"].top);
    assert!(rectangles["hero"].right() < rectangles["bridge"].left);
    assert_eq!(
        (rectangles["outside"].left, rectangles["outside"].top),
        (1700.0, 400.0)
    );
}

#[test]
fn random_boards_keep_disjoint_zones_and_one_video_column() {
    let mut random = SplitMix(0x20e5);
    for case in 0..300 {
        let mut board = random_board(&mut random);
        let snap = (case % 2 == 0).then_some(8.0);
        let arrangement = board.arrange(ArrangeScope::All, snap);
        if let Some(grid) = snap {
            for (_, position) in arrangement.positions() {
                assert_eq!(position.x() % grid, 0.0, "case {case}");
                assert_eq!(position.y() % grid, 0.0, "case {case}");
            }
        }
        board.apply(arrangement);
        let rectangles = board.rectangles();
        assert_no_overlaps(&rectangles, &format!("case {case}"));

        let mut zones: [Vec<&str>; 4] = Default::default();
        for (node, hint) in &board.hints {
            let linked = board.lines.iter().any(|line| {
                line.source() != line.target() && (line.source() == node || line.target() == node)
            }) || board.reference_links.iter().any(|(_, user)| user == node);
            let zone = match hint.role() {
                SemanticNodeRole::GenerationVideo => 2,
                _ if !linked => continue,
                SemanticNodeRole::GenerationImage | SemanticNodeRole::Media => 1,
                SemanticNodeRole::GenerationAudio | SemanticNodeRole::MediaAudio => 3,
                _ => 0,
            };
            zones[zone].push(node.as_str());
        }
        for video in &zones[2] {
            assert_eq!(
                rectangles[*video].left, rectangles[zones[2][0]].left,
                "case {case}"
            );
        }
        let ranges: Vec<(f64, f64)> = zones
            .iter()
            .filter(|names| !names.is_empty())
            .map(|names| horizontal_range(&rectangles, names))
            .collect();
        for pair in ranges.windows(2) {
            assert!(pair[0].1 + 100.0 < pair[1].0, "case {case}");
        }
    }
}

#[test]
fn three_hundred_cards_arrange_in_reasonable_time() {
    let mut cards = Vec::new();
    let mut lines = Vec::new();
    for hero in 0..6 {
        cards.push((
            card(&format!("hero-{hero}"), 0.0, hero as f64 * 50.0, None),
            SemanticNodeRole::Character,
        ));
    }
    for shot in 0..120 {
        let name = format!("shot-{shot}");
        let key = format!("key-{shot}");
        cards.push((card(&name, shot as f64 * 400.0, 0.0, None), VIDEO));
        cards.push((card(&key, shot as f64 * 400.0, 600.0, None), IMAGE));
        lines.push(link(&key, &name, ProjectionPurpose::FirstFrame));
        lines.push(link(
            &format!("hero-{}", shot % 6),
            &name,
            ProjectionPurpose::Prompt,
        ));
        if shot > 0 {
            let previous = format!("shot-{}", shot - 1);
            lines.push(link(&previous, &name, ProjectionPurpose::Sequence));
            lines.push(link(&previous, &key, ProjectionPurpose::StructuralInput));
        }
    }
    for note in 0..54 {
        cards.push((
            card(&format!("note-{note}"), note as f64 * 30.0, 2000.0, None),
            SemanticNodeRole::Note,
        ));
    }
    assert_eq!(cards.len(), 300);
    let mut board = Board::new(cards, lines);
    let started = Instant::now();
    let arrangement = board.arrange(ArrangeScope::All, Some(8.0));
    assert!(started.elapsed() < Duration::from_secs(5));
    board.apply(arrangement);
    assert_no_overlaps(&board.rectangles(), "300 cards");
}
