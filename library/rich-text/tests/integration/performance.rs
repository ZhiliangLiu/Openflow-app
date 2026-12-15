extern crate gpui_kit as gpui;

use gpui::base::test_support::texts;
use gpui::{
    App, Bounds, Context, Entity, IntoElement, Modifiers, Pixels, Render, TestAppContext,
    VisualTestContext, Window, point, px,
};
use rich_text::{RichTextEditor, perf_counters, reset_perf_counters};
use theme::{ThemePreference, ThemeRegistry};

const COMPLEX_TABLE: &str = include_str!("../fixtures/complex-html-table.md");
const LARGE_TEXT_CHARACTERS: usize = 100_000;
const LARGE_TABLE_ROWS: usize = 1_000;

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

fn is_edited(cx: &mut VisualTestContext, host: &Entity<Host>) -> bool {
    cx.update(|_, cx| host.read(cx).editor.read(cx).is_edited())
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

fn large_document_with_table() -> String {
    let mut document = String::with_capacity(300_000);
    document.push_str("Opening paragraph target\n\n");
    document.push_str("| Index | Label | Description | Value |\n| --- | --- | --- | --- |\n");
    for row in 1..=LARGE_TABLE_ROWS {
        document.push_str(&format!(
            "| {row} | Row {row} label | Row {row} description text | {} |\n",
            row * 3
        ));
    }
    document.push('\n');
    let mut characters = document.chars().count();
    let mut section_index = 0usize;
    while characters < LARGE_TEXT_CHARACTERS {
        section_index += 1;
        let section = format!(
            "## Section {section_index}\n\nParagraph {section_index} keeps mixed content editable while preserving byte-exact source ranges for every untouched block in the large document workload.\n\n"
        );
        characters += section.chars().count();
        document.push_str(&section);
    }
    document
}

#[gpui_kit::test]
fn large_document_local_edits_avoid_full_reassemble_and_full_table_projection(
    cx: &mut TestAppContext,
) {
    let source = large_document_with_table();
    assert!(source.chars().count() >= LARGE_TEXT_CHARACTERS);
    let (host, test_cx) = mount(cx, &source);
    draw(test_cx);
    assert!(!is_edited(test_cx, &host));
    assert_eq!(edited_source(test_cx, &host), None);

    click_end(test_cx, "Opening paragraph target");
    draw(test_cx);
    reset_perf_counters();
    test_cx.simulate_keystrokes("x");
    draw(test_cx);
    let paragraph_counters = perf_counters();
    assert_eq!(paragraph_counters.full_reassembles, 0);
    assert_eq!(paragraph_counters.full_block_scans, 0);
    assert_eq!(paragraph_counters.full_table_projections, 0);
    assert!(is_edited(test_cx, &host));

    click_end(test_cx, "Row 1 label");
    draw(test_cx);
    reset_perf_counters();
    test_cx.simulate_keystrokes("z");
    draw(test_cx);
    let table_counters = perf_counters();
    assert_eq!(table_counters.full_reassembles, 0);
    assert_eq!(table_counters.full_block_scans, 0);
    assert_eq!(table_counters.full_table_projections, 0);
    assert!(is_edited(test_cx, &host));
}

#[gpui_kit::test]
fn merged_table_forward_and_reverse_drag_select_identical_cells(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, COMPLEX_TABLE);
    draw(test_cx);

    click_start(test_cx, "1");
    extend_to_end(test_cx, "固定");
    test_cx.simulate_keystrokes(&command("c"));
    let forward_copy = clipboard(test_cx);

    click_end(test_cx, "固定");
    extend_to_end(test_cx, "1");
    test_cx.simulate_keystrokes(&command("c"));
    let reverse_copy = clipboard(test_cx);

    assert_eq!(forward_copy, reverse_copy);
    assert!(forward_copy.contains("1"));
    assert!(forward_copy.contains("远景"));
    assert!(forward_copy.contains("固定"));
    assert!(forward_copy.contains("近景"));
    assert!(forward_copy.contains("推"));
    assert!(!is_edited(test_cx, &host));
}

#[gpui_kit::test]
fn undo_and_manual_edit_back_to_original_clear_edited_state(cx: &mut TestAppContext) {
    let source = "First line\n\nSecond line\n";
    let (host, test_cx) = mount(cx, source);
    draw(test_cx);
    assert!(!is_edited(test_cx, &host));
    assert_eq!(edited_source(test_cx, &host), None);

    click_end(test_cx, "First line");
    test_cx.simulate_keystrokes("!");
    draw(test_cx);
    assert!(is_edited(test_cx, &host));
    assert_eq!(
        edited_source(test_cx, &host).as_deref(),
        Some("First line!\n\nSecond line\n")
    );

    test_cx.simulate_keystrokes(&command("z"));
    draw(test_cx);
    assert!(!is_edited(test_cx, &host));
    assert_eq!(edited_source(test_cx, &host), None);

    test_cx.simulate_keystrokes("!");
    draw(test_cx);
    assert!(is_edited(test_cx, &host));

    test_cx.simulate_keystrokes("backspace");
    draw(test_cx);
    assert!(!is_edited(test_cx, &host));
    assert_eq!(edited_source(test_cx, &host), None);
}
