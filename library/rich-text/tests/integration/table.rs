extern crate gpui_kit as gpui;

use gpui::base::test_support::texts;
use gpui::{
    App, Bounds, Context, Entity, IntoElement, Modifiers, Pixels, Render, TestAppContext,
    VisualTestContext, Window, point, px,
};
use rich_text::{EditError, EditorCommand, RichTextEditor, TableCommand};
use theme::{ThemePreference, ThemeRegistry};

const COMPLEX_TABLE: &str = include_str!("../fixtures/complex-html-table.md");

struct Host {
    editor: Entity<RichTextEditor>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.editor.clone()
    }
}

fn install_theme(cx: &mut App) {
    gpui::init(cx);
    theme::install(
        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
        cx,
    );
}

fn mount<'a>(
    cx: &'a mut TestAppContext,
    source: &str,
) -> (Entity<Host>, &'a mut VisualTestContext) {
    cx.update(install_theme);
    cx.add_window_view(|window, cx| Host {
        editor: RichTextEditor::open(source, window, cx).expect("fixture opens"),
    })
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn text_bounds(cx: &mut VisualTestContext, needle: &str) -> Bounds<Pixels> {
    cx.update(|window, _| {
        texts(window)
            .into_iter()
            .find(|snapshot| snapshot.text() == needle)
            .map(|snapshot| snapshot.bounds())
            .expect("rendered text")
    })
}

fn click_start(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds(cx, needle);
    cx.simulate_click(
        point(bounds.left() + px(0.5), bounds.center().y),
        Modifiers::default(),
    );
}

fn click_end(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds(cx, needle);
    cx.simulate_click(
        point(bounds.right() - px(0.5), bounds.center().y),
        Modifiers::default(),
    );
}

fn extend_to_end(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds(cx, needle);
    cx.simulate_click(
        point(bounds.right() - px(0.5), bounds.center().y),
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
}

fn command(key: &str) -> String {
    format!(
        "{}-{key}",
        if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        }
    )
}

fn edited_source(cx: &mut VisualTestContext, host: &Entity<Host>) -> Option<String> {
    cx.update(|_, cx| {
        host.read(cx)
            .editor
            .read(cx)
            .edited_source()
            .map(str::to_string)
    })
}

fn clipboard(cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap_or_default()
}

fn execute(
    cx: &mut VisualTestContext,
    host: &Entity<Host>,
    command: EditorCommand,
) -> Result<(), EditError> {
    host.update_in(cx, |host, window, cx| {
        let editor = host.editor.clone();
        editor.update(cx, |editor, cx| editor.execute(command, window, cx))
    })
}

fn rendered_texts(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| {
        texts(window)
            .into_iter()
            .map(|snapshot| snapshot.text().to_string())
            .collect()
    })
}

fn table_rows(edited: &str) -> usize {
    edited.matches("<tr>").count()
}

#[gpui_kit::test]
fn opens_legacy_table_in_rich_mode(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, COMPLEX_TABLE);
    draw(test_cx);
    assert!(!test_cx.update(|_, cx| host.read(cx).editor.read(cx).has_opaque_blocks()));
    let rendered = rendered_texts(test_cx);
    assert!(rendered.iter().any(|text| text == "镜号"));
    assert!(rendered.iter().any(|text| text == "2 个镜头"));
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn unedited_legacy_table_round_trips_bytes(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, COMPLEX_TABLE);
    draw(test_cx);
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn editing_cell_rewrites_only_table_block(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, COMPLEX_TABLE);
    draw(test_cx);
    click_end(test_cx, "远景");
    test_cx.simulate_keystrokes("backspace");
    let edited = edited_source(test_cx, &host).expect("edit produced source");
    let original_table = COMPLEX_TABLE
        .lines()
        .find(|line| line.starts_with("<table"))
        .expect("fixture has a table");
    for line in COMPLEX_TABLE.lines().filter(|line| *line != original_table) {
        if !line.is_empty() {
            assert!(edited.contains(line), "untouched line changed: {line}");
        }
    }
    assert!(!edited.contains(original_table));
    assert!(edited.contains("<p>远</p><p>人物入画</p>"));
    assert!(edited.contains("rowspan=\"2\""));
}

#[gpui_kit::test]
fn written_table_reopens_with_same_structure(cx: &mut TestAppContext) {
    let edited = {
        let (host, test_cx) = mount(cx, COMPLEX_TABLE);
        draw(test_cx);
        click_end(test_cx, "固定");
        test_cx.simulate_keystrokes("backspace");
        edited_source(test_cx, &host).expect("edit produced source")
    };
    assert!(edited.contains("<p>固</p>"));
    assert!(edited.contains("rowspan=\"2\""));
    assert!(edited.contains("colspan=\"2\""));
    assert_eq!(table_rows(&edited), 4);
    cx.update(install_theme);
    let (host, test_cx) = cx.add_window_view(|window, cx| Host {
        editor: RichTextEditor::open(&edited, window, cx).expect("written table reopens"),
    });
    draw(test_cx);
    assert_eq!(edited_source(test_cx, &host), None);
    let mut rendered = rendered_texts(test_cx);
    rendered.sort();
    rendered.dedup();
    for expected in [
        "镜头清单",
        "下表来自旧版富文本编辑器保存的文档。",
        "镜号",
        "画面与机位",
        "1",
        "远景",
        "人物入画",
        "固",
        "近景",
        "推",
        "合计",
        "2 个镜头",
    ] {
        assert!(rendered.iter().any(|text| text == expected), "{expected}");
    }
    assert!(!rendered.iter().any(|text| text == "固定"));
    click_start(test_cx, "合计");
    execute(
        test_cx,
        &host,
        EditorCommand::Table(TableCommand::InsertRowAfter),
    )
    .expect("reopened table accepts a row");
    let appended = edited_source(test_cx, &host).expect("reopened table rewrites");
    assert_eq!(table_rows(&appended), 5);
}

#[gpui_kit::test]
fn tab_moves_between_cells_and_adds_row_at_end(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, COMPLEX_TABLE);
    draw(test_cx);
    click_start(test_cx, "镜号");
    test_cx.simulate_keystrokes("tab");
    test_cx.simulate_keystrokes("delete");
    let moved = edited_source(test_cx, &host).expect("deleting in the next cell produced source");
    assert!(moved.contains("<p>面与机位</p>"));
    execute(test_cx, &host, EditorCommand::Undo).expect("undo applies");
    assert_eq!(edited_source(test_cx, &host), None);
    click_end(test_cx, "2 个镜头");
    test_cx.simulate_keystrokes("tab");
    let appended = edited_source(test_cx, &host).expect("appending a row produced source");
    assert_eq!(table_rows(&appended), 5);
    test_cx.simulate_keystrokes("tab tab");
    assert_eq!(
        table_rows(&edited_source(test_cx, &host).expect("selection moved")),
        5
    );
    test_cx.simulate_keystrokes("tab");
    assert_eq!(
        table_rows(&edited_source(test_cx, &host).expect("row appended")),
        6
    );
}

#[gpui_kit::test]
fn cell_selection_is_rectangular_across_spans(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, COMPLEX_TABLE);
    draw(test_cx);
    click_start(test_cx, "固定");
    extend_to_end(test_cx, "近景");
    test_cx.simulate_keystrokes(&command("c"));
    assert_eq!(
        clipboard(test_cx),
        "远景\n人物入画\n固定\n近景\n推".to_string()
    );
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn cut_cell_selection_clears_rectangle(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, COMPLEX_TABLE);
    draw(test_cx);
    click_start(test_cx, "固定");
    extend_to_end(test_cx, "近景");
    test_cx.simulate_keystrokes(&command("x"));
    let edited = edited_source(test_cx, &host).expect("cut produces source");
    for cleared in ["固定", "近景", "远景", "人物入画", "推"] {
        assert!(
            !edited.contains(cleared),
            "{cleared} still present: {edited}"
        );
    }
    assert!(edited.contains("镜号"));
    assert!(edited.contains("2 个镜头"));
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn table_edits_undo_and_redo(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, COMPLEX_TABLE);
    draw(test_cx);
    click_end(test_cx, "固定");
    execute(
        test_cx,
        &host,
        EditorCommand::Table(TableCommand::DeleteRow),
    )
    .expect("delete row applies");
    let deleted = edited_source(test_cx, &host).expect("delete row produced source");
    assert_eq!(table_rows(&deleted), 3);
    execute(test_cx, &host, EditorCommand::Undo).expect("undo applies");
    assert_eq!(edited_source(test_cx, &host), None);
    execute(test_cx, &host, EditorCommand::Redo).expect("redo applies");
    assert_eq!(edited_source(test_cx, &host), Some(deleted));
}
