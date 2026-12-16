extern crate gpui_kit as gpui;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use gpui::base::test_support::{snapshots, texts};
use gpui::test::{TestInput, TestWindowExt as _};
use gpui::{
    App, Bounds, Context, ElementInputHandler, Entity, InputHandler as _, IntoElement, Modifiers,
    Pixels, Render, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window, point, px,
    size,
};
use rich_text::{
    EditorCommand, EditorEvent, ReferenceCatalog, ReferenceCategory, ReferenceDisplay,
    ReferenceSpan, RichTextEditor,
};
use theme::{ThemePreference, ThemeRegistry};

struct Host {
    editor: Entity<RichTextEditor>,
    events: Rc<RefCell<Vec<EditorEvent>>>,
    _subscription: gpui::Subscription,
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
    cx.add_window_view(|window, cx| {
        let editor = RichTextEditor::open(source, window, cx).expect("fixture opens");
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        let subscription = cx.subscribe(&editor, move |_, _, event: &EditorEvent, _| {
            sink.borrow_mut().push(event.clone());
        });
        Host {
            editor,
            events,
            _subscription: subscription,
        }
    })
}

fn catalog() -> ReferenceCatalog {
    ReferenceCatalog::from_spans([
        ReferenceSpan::new(
            "@{linxiao}",
            ReferenceDisplay::new("林霄")
                .category(ReferenceCategory::Entity)
                .accessibility_label("实体 林霄"),
        ),
        ReferenceSpan::new(
            "@{linxiao/elder}",
            ReferenceDisplay::new("林霄 · 老年")
                .category(ReferenceCategory::Variant)
                .accessibility_label("实体 林霄，变体 老年"),
        ),
    ])
}

fn set_references(cx: &mut VisualTestContext, host: &Entity<Host>, references: ReferenceCatalog) {
    host.update(cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.set_references(references, cx));
    });
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
}

fn rendered_labels(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .filter_map(|snapshot| snapshot.label().map(str::to_string))
            .collect()
    })
}

fn chip_bounds(cx: &mut VisualTestContext, label: &str) -> Bounds<Pixels> {
    cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .find(|snapshot| snapshot.label() == Some(label))
            .map(|snapshot| snapshot.bounds())
            .expect("rendered chip")
    })
}

fn click_chip_right(cx: &mut VisualTestContext, label: &str) {
    let bounds = chip_bounds(cx, label);
    cx.simulate_click(
        point(bounds.right() - px(0.5), bounds.center().y),
        Modifiers::default(),
    );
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

fn text_bounds_containing(cx: &mut VisualTestContext, needle: &str) -> Bounds<Pixels> {
    cx.update(|window, _| {
        texts(window)
            .into_iter()
            .find(|snapshot| snapshot.text().contains(needle))
            .map(|snapshot| snapshot.bounds())
            .expect("rendered text")
    })
}

fn click_left(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds(cx, needle);
    cx.simulate_click(
        point(bounds.left() + px(0.5), bounds.center().y),
        Modifiers::default(),
    );
}

fn click_left_containing(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds_containing(cx, needle);
    cx.simulate_click(
        point(bounds.left() + px(0.5), bounds.center().y),
        Modifiers::default(),
    );
}

fn click_right(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds(cx, needle);
    cx.simulate_click(
        point(bounds.right() - px(0.5), bounds.center().y),
        Modifiers::default(),
    );
}

fn click_right_containing(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds_containing(cx, needle);
    cx.simulate_click(
        point(bounds.right() - px(0.5), bounds.center().y),
        Modifiers::default(),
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

fn source_text(cx: &mut VisualTestContext, host: &Entity<Host>) -> String {
    cx.update(|_, cx| host.read(cx).editor.read(cx).source_text().to_string())
}

fn execute(
    cx: &mut VisualTestContext,
    host: &Entity<Host>,
    command: EditorCommand,
) -> Result<(), rich_text::EditError> {
    host.update_in(cx, |host, window, cx| {
        let editor = host.editor.clone();
        editor.update(cx, |editor, cx| editor.execute(command, window, cx))
    })
}

fn with_input<R>(
    cx: &mut VisualTestContext,
    host: &Entity<Host>,
    step: impl FnOnce(&mut TestInput<'_>, &mut App) -> R,
) -> R {
    cx.update(|window, cx| {
        let editor = host.read(cx).editor.clone();
        let bounds = window.find("rich-text-editor").bounds();
        let mut input = TestInput::new(ElementInputHandler::new(bounds, editor), window);
        step(&mut input, cx)
    })
}

fn with_handler<R>(
    cx: &mut VisualTestContext,
    editor: Entity<RichTextEditor>,
    step: impl FnOnce(&mut ElementInputHandler<RichTextEditor>, &mut Window, &mut App) -> R,
) -> R {
    cx.update(|window, cx| {
        let bounds = window.find("rich-text-editor").bounds();
        let mut handler = ElementInputHandler::new(bounds, editor);
        step(&mut handler, window, cx)
    })
}

fn events(cx: &mut VisualTestContext, host: &Entity<Host>) -> Vec<EditorEvent> {
    host.read_with(cx, |host, _| host.events.borrow().clone())
}

#[gpui_kit::test]
fn chips_render_host_names_and_accessibility_labels(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "@{linxiao} 推开木门。\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "实体 林霄"),
        "{labels:?}"
    );
    let bounds = chip_bounds(test_cx, "实体 林霄");
    assert!(bounds.size.width > px(0.));
    assert!(bounds.size.height > px(0.));
    click_chip_right(test_cx, "实体 林霄");
    assert!(
        events(test_cx, &host)
            .iter()
            .any(|event| event == &EditorEvent::ReferenceActivated("@{linxiao}".to_string())),
        "{:?}",
        events(test_cx, &host)
    );
}

#[gpui_kit::test]
fn arrow_keys_skip_chips_and_backspace_removes_them_whole(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_right(test_cx, "甲 ");
    test_cx.simulate_keystrokes("right");
    test_cx.simulate_input("x");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{linxiao}x 乙\n".to_string())
    );
    test_cx.simulate_keystrokes("backspace");
    assert_eq!(edited_source(test_cx, &host), None);
    test_cx.simulate_keystrokes("backspace");
    assert_eq!(edited_source(test_cx, &host), Some("甲  乙\n".to_string()));
}

#[gpui_kit::test]
fn delete_at_chip_start_removes_it_whole(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_right(test_cx, "甲 ");
    test_cx.simulate_keystrokes("delete");
    assert_eq!(edited_source(test_cx, &host), Some("甲  乙\n".to_string()));
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(edited_source(test_cx, &host), None);
    test_cx.simulate_keystrokes("right");
    test_cx.simulate_keystrokes("backspace");
    assert_eq!(edited_source(test_cx, &host), Some("甲  乙\n".to_string()));
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(edited_source(test_cx, &host), None);
    test_cx.simulate_keystrokes(&command("shift-z"));
    assert_eq!(edited_source(test_cx, &host), Some("甲  乙\n".to_string()));
}

#[gpui_kit::test]
fn selection_over_chip_deletes_the_whole_chip(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_right(test_cx, "甲 ");
    test_cx.simulate_keystrokes("shift-right");
    test_cx.simulate_input("丙");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 丙 乙\n".to_string())
    );
}

#[gpui_kit::test]
fn selection_over_chip_copies_display_text_and_raw_source(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_left(test_cx, "甲 ");
    let after_click = host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).selected_source_text()
    });
    test_cx.simulate_keystrokes("shift-right");
    let after_one = host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).selected_source_text()
    });
    test_cx.simulate_keystrokes("shift-right");
    let selected = host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).selected_source_text()
    });
    assert_eq!(
        (after_click, after_one, selected),
        ("".into(), "甲".into(), "甲 ".into())
    );
    test_cx.simulate_keystrokes("shift-right");
    let selected = host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).selected_source_text()
    });
    assert_eq!(selected, "甲 @{linxiao}");
    test_cx.simulate_keystrokes(&command("c"));
    let clipboard = test_cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("clipboard entry");
    assert_eq!(clipboard.text().as_deref(), Some("甲 林霄"));
    let metadata = clipboard.metadata().expect("private metadata");
    assert!(metadata.contains("甲 @{linxiao}"), "{metadata}");
}

#[gpui_kit::test]
fn ime_composition_replaces_a_chip_whole(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(Some(2..3), "n", Some(1..1), cx);
    });
    assert_eq!(edited_source(test_cx, &host), None);
    with_input(test_cx, &host, |input, cx| input.commit_text("你", cx));
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 你 乙\n".to_string())
    );
}

#[gpui_kit::test]
fn clipboard_round_trip_keeps_source_and_recreates_chip(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "前 @{linxiao} 后\n");
    set_references(test_cx, &host, catalog());
    host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, _| {
            editor.set_reference_project(Some("project-a".to_string()));
        });
    });
    draw(test_cx);
    click_left(test_cx, "前 ");
    test_cx.simulate_keystrokes(&command("a"));
    test_cx.simulate_keystrokes(&command("c"));
    let clipboard = test_cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("clipboard entry");
    assert_eq!(clipboard.text().as_deref(), Some("前 林霄 后"));
    let metadata = clipboard.metadata().expect("private reference metadata");
    assert!(metadata.contains("@{linxiao}"), "{metadata}");
    test_cx.simulate_keystrokes(&command("v"));
    let pasted = match events(test_cx, &host).as_slice() {
        [EditorEvent::PasteRequested { text, paths }] => {
            assert!(paths.is_empty());
            text.clone().expect("text pasted")
        }
        other => panic!("unexpected events: {other:?}"),
    };
    assert_eq!(pasted, "前 @{linxiao} 后");
    execute(test_cx, &host, EditorCommand::InsertText(pasted)).expect("paste inserts");
    assert_eq!(source_text(test_cx, &host), "前 @{linxiao} 后\n");
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "实体 林霄"),
        "{labels:?}"
    );
}

#[gpui_kit::test]
fn find_and_replace_skips_chips_and_reports_the_count(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "林霄 你好 @{linxiao}\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let summary = host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.find("林霄", false, true, cx))
    });
    assert_eq!(summary.matches, 2);
    let replaced = host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.replace_all("林霄", "X", false, cx))
    });
    let replaced = replaced.expect("replace applies");
    assert_eq!((replaced.replaced, replaced.skipped), (1, 1));
    assert_eq!(
        edited_source(test_cx, &host),
        Some("X 你好 @{linxiao}\n".to_string())
    );
    let found = host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.find_in_source("linxiao", false, true, cx)
        })
    });
    assert_eq!(found.matches, 1);
}

#[gpui_kit::test]
fn replace_current_skips_a_chip_and_replaces_the_next_match(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "@{linxiao} 林霄\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let replaced = host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.replace_current("林霄", "Y", false, cx)
        })
    });
    let replaced = replaced.expect("replace applies");
    assert_eq!((replaced.replaced, replaced.skipped), (1, 1));
    assert_eq!(
        edited_source(test_cx, &host),
        Some("@{linxiao} Y\n".to_string())
    );
}

#[gpui_kit::test]
fn source_toggle_keeps_selection_and_restores_chips(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_chip_right(test_cx, "实体 林霄");
    host.update_in(test_cx, |host, window, cx| {
        host.editor
            .update(cx, |editor, cx| editor.toggle_source_mode(window, cx));
    });
    draw(test_cx);
    assert!(host.read_with(test_cx, |host, cx| host.editor.read(cx).source_mode()));
    let labels = rendered_labels(test_cx);
    assert!(
        !labels.iter().any(|label| label == "实体 林霄"),
        "{labels:?}"
    );
    test_cx.simulate_input("x");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{linxiao}x 乙\n".to_string())
    );
    host.update_in(test_cx, |host, window, cx| {
        host.editor
            .update(cx, |editor, cx| editor.toggle_source_mode(window, cx));
    });
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "实体 林霄"),
        "{labels:?}"
    );
}

#[gpui_kit::test]
fn source_mode_finds_and_replaces_inside_reference_source(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    host.update_in(test_cx, |host, window, cx| {
        host.editor
            .update(cx, |editor, cx| editor.set_source_mode(true, window, cx));
    });
    let found = host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.find_in_source("linxiao", false, true, cx)
        })
    });
    assert_eq!(found.matches, 1);
    let replaced = host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.replace_all_in_source("linxiao", "elder", false, cx)
        })
    });
    assert_eq!(replaced.expect("replace works").replaced, 1);
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{elder} 乙\n".to_string())
    );
}

#[gpui_kit::test]
fn source_mode_can_edit_the_heading_anchor(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "## 客栈初遇 {#s01}\n");
    draw(test_cx);
    host.update_in(test_cx, |host, window, cx| {
        host.editor
            .update(cx, |editor, cx| editor.set_source_mode(true, window, cx));
    });
    let replaced = host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.replace_all_in_source("{#s01}", "{#s02}", false, cx)
        })
    });
    assert_eq!(replaced.expect("replace applies").replaced, 1);
    assert_eq!(
        edited_source(test_cx, &host),
        Some("## 客栈初遇 {#s02}\n".to_string())
    );
}

#[gpui_kit::test]
fn source_toggle_does_not_mark_the_document_edited(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    for _ in 0..2 {
        host.update_in(test_cx, |host, window, cx| {
            host.editor
                .update(cx, |editor, cx| editor.toggle_source_mode(window, cx));
        });
    }
    assert_eq!(edited_source(test_cx, &host), None);
    assert_eq!(source_text(test_cx, &host), "甲 @{linxiao} 乙\n");
}

#[gpui_kit::test]
fn replacing_the_reference_at_the_caret_is_one_undo_step(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_chip_right(test_cx, "实体 林霄");
    let found = host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).reference_at_caret()
    });
    assert_eq!(found.as_deref(), Some("@{linxiao}"));
    let replaced = host
        .update_in(test_cx, |host, window, cx| {
            host.editor.update(cx, |editor, cx| {
                editor.replace_reference_at_caret("@{linxiao/elder}", window, cx)
            })
        })
        .expect("replacement applies");
    assert!(replaced);
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{linxiao/elder} 乙\n".to_string())
    );
    assert_eq!(
        host.read_with(test_cx, |host, cx| host
            .editor
            .read(cx)
            .selected_source_text()),
        "@{linxiao/elder}"
    );
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn replacing_the_reference_at_the_caret_keeps_the_next_edit_on_the_same_chip(
    cx: &mut TestAppContext,
) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙 @{linxiao/elder} 丙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = chip_bounds(test_cx, "实体 林霄");
    test_cx.simulate_click(bounds.center(), Modifiers::default());
    host.update_in(test_cx, |host, window, cx| {
        host.editor
            .update(cx, |editor, cx| {
                editor.replace_reference_at_caret("@{linxiao/elder}", window, cx)
            })
            .expect("first replacement applies");
    });
    let selected_after_first = host.read_with(test_cx, |host, cx| {
        (
            host.editor.read(cx).selected_source_text(),
            host.editor.read(cx).reference_at_caret(),
        )
    });
    assert_eq!(
        selected_after_first,
        (
            "@{linxiao/elder}".to_string(),
            Some("@{linxiao/elder}".to_string())
        )
    );
    host.update_in(test_cx, |host, window, cx| {
        host.editor
            .update(cx, |editor, cx| {
                editor.replace_reference_at_caret("@{linxiao/elder#desc}", window, cx)
            })
            .expect("second replacement applies");
    });
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{linxiao/elder#desc} 乙 @{linxiao/elder} 丙\n".to_string())
    );
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{linxiao/elder} 乙 @{linxiao/elder} 丙\n".to_string())
    );
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn chip_source_toggle_reveals_only_the_chip_under_the_caret(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙 @{linxiao/elder} 丙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_chip_right(test_cx, "实体 林霄");
    execute(test_cx, &host, EditorCommand::ToggleReferenceSource).expect("source toggle applies");
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        !labels.iter().any(|label| label == "实体 林霄"),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|label| label == "实体 林霄，变体 老年"),
        "{labels:?}"
    );
    assert_eq!(edited_source(test_cx, &host), None);
    execute(test_cx, &host, EditorCommand::ToggleReferenceSource).expect("source toggle applies");
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "实体 林霄"),
        "{labels:?}"
    );
}

#[gpui_kit::test]
fn repeated_display_matches_inside_one_chip_map_once(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "@{linxiao}\n");
    let mut references = catalog();
    references.insert(ReferenceSpan::new(
        "@{linxiao}",
        ReferenceDisplay::new("林林").accessibility_label("实体 林林"),
    ));
    set_references(test_cx, &host, references);
    draw(test_cx);
    let found = host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.find("林", false, true, cx))
    });
    assert_eq!(found.matches, 1);
    let replaced = host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.replace_all("林", "X", false, cx))
    });
    let replaced = replaced.expect("replace reports protection");
    assert_eq!((replaced.replaced, replaced.skipped), (0, 1));
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn legacy_table_cells_share_the_chip_projection(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(
        cx,
        "<table><tr><td colspan=\"2\">@{linxiao}</td></tr><tr><td>a</td><td>b</td></tr></table>\n",
    );
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "实体 林霄"),
        "{labels:?}"
    );
}

#[gpui_kit::test]
fn task_list_items_share_the_chip_projection(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "- [ ] @{linxiao} 待办\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "实体 林霄"),
        "{labels:?}"
    );
    click_chip_right(test_cx, "实体 林霄");
    test_cx.simulate_keystrokes("backspace");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("- [ ]  待办\n".to_string())
    );
}

#[gpui_kit::test]
fn heading_anchor_renders_as_a_label_and_writes_back_unchanged(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "## 客栈初遇 {#s01}\n\n正文\n");
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label.contains("{#s01}")),
        "{labels:?}"
    );
    let bounds = chip_bounds(test_cx, "Section anchor {#s01}");
    test_cx.simulate_click(
        point(bounds.left() + px(0.5), bounds.center().y),
        Modifiers::default(),
    );
    test_cx.simulate_input("！");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("## 客栈初遇 ！{#s01}\n\n正文\n".to_string())
    );
}

#[gpui_kit::test]
fn per_key_render_stays_within_the_input_budget(cx: &mut TestAppContext) {
    let mut source = String::new();
    for index in 0..120 {
        source.push_str(&format!(
            "第{index}段 @{{linxiao}} @{{linxiao/elder}} 这是用于测量连续按键渲染预算的长提示词内容。\n\n"
        ));
    }
    let (host, test_cx) = mount(cx, &source);
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = text_bounds_containing(test_cx, "第0段");
    test_cx.simulate_click(
        point(bounds.left() + px(0.5), bounds.center().y),
        Modifiers::default(),
    );
    let mut input_durations = Vec::new();
    let mut draw_durations = Vec::new();
    for _ in 0..30 {
        let input_started = Instant::now();
        test_cx.simulate_input("x");
        input_durations.push(input_started.elapsed());
        let draw_started = Instant::now();
        draw(test_cx);
        draw_durations.push(draw_started.elapsed());
    }
    input_durations.sort();
    draw_durations.sort();
    let input_p95 = input_durations[input_durations.len() * 95 / 100];
    let draw_p95 = draw_durations[draw_durations.len() * 95 / 100];
    let budget = if cfg!(debug_assertions) {
        std::time::Duration::from_millis(400)
    } else {
        std::time::Duration::from_secs_f64(0.0167)
    };
    assert!(
        input_p95 <= budget && draw_p95 <= budget,
        "p95 per-key input took {input_p95:?}, draw {draw_p95:?}, budget {budget:?}"
    );
}

fn word_forward() -> &'static str {
    if cfg!(target_os = "macos") {
        "alt-right"
    } else {
        "ctrl-right"
    }
}

#[gpui_kit::test]
fn word_motion_snaps_to_a_chip_boundary(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_left(test_cx, "甲 ");
    test_cx.simulate_keystrokes("right");
    test_cx.simulate_keystrokes(word_forward());
    test_cx.simulate_input("x");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 x@{linxiao} 乙\n".to_string())
    );
}

#[gpui_kit::test]
fn home_and_end_keep_a_chip_whole(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_left(test_cx, "甲 ");
    test_cx.simulate_keystrokes("end");
    test_cx.simulate_input("z");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{linxiao} 乙z\n".to_string())
    );
    test_cx.simulate_keystrokes("home");
    test_cx.simulate_input("y");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("y甲 @{linxiao} 乙z\n".to_string())
    );
}

#[gpui_kit::test]
fn home_and_end_keep_the_heading_anchor_last(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "## 标题 {#s01}\n");
    draw(test_cx);
    click_left(test_cx, "标题 ");
    test_cx.simulate_keystrokes("end");
    test_cx.simulate_input("！");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("## 标题 ！{#s01}\n".to_string())
    );
    test_cx.simulate_keystrokes("home");
    test_cx.simulate_input("你");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("## 你标题 ！{#s01}\n".to_string())
    );
}

#[gpui_kit::test]
fn cut_over_a_chip_removes_it_whole_and_copies_the_source(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_right(test_cx, "甲 ");
    test_cx.simulate_keystrokes("shift-right");
    test_cx.simulate_keystrokes(&command("x"));
    assert_eq!(edited_source(test_cx, &host), Some("甲  乙\n".to_string()));
    let clipboard = test_cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("clipboard entry");
    assert_eq!(clipboard.text().as_deref(), Some("林霄"));
    assert!(
        clipboard
            .metadata()
            .is_some_and(|metadata| metadata.contains("@{linxiao}")),
        "{:?}",
        clipboard.metadata()
    );
}

#[gpui_kit::test]
fn enter_on_a_selected_chip_requests_the_picker(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_right(test_cx, "甲 ");
    test_cx.simulate_keystrokes("shift-right");
    test_cx.simulate_keystrokes("enter");
    assert_eq!(source_text(test_cx, &host), "甲 @{linxiao} 乙\n");
    assert!(
        events(test_cx, &host)
            .iter()
            .any(|event| event == &EditorEvent::ReferenceActivated("@{linxiao}".to_string())),
        "{:?}",
        events(test_cx, &host)
    );
}

#[gpui_kit::test]
fn secondary_click_on_a_chip_requests_the_definition(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "@{linxiao} 推开木门。\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = chip_bounds(test_cx, "实体 林霄");
    let modifiers = test_cx.update(|_, cx| Modifiers::secondary_key(cx));
    test_cx.simulate_click(bounds.center(), modifiers);
    assert!(
        events(test_cx, &host)
            .iter()
            .any(|event| event == &EditorEvent::ReferenceJumpRequested("@{linxiao}".to_string())),
        "{:?}",
        events(test_cx, &host)
    );
}

#[gpui_kit::test]
fn a_secondary_click_during_composition_does_not_request_the_definition(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = chip_bounds(test_cx, "实体 林霄");
    let editor = host.read_with(test_cx, |host, _| host.editor.clone());
    let caret = "甲 @{linxiao} 乙".encode_utf16().count();
    with_handler(test_cx, editor, |handler, window, cx| {
        handler.replace_and_mark_text_in_range(Some(caret..caret), "n", Some(1..1), window, cx);
    });
    assert!(host.read_with(test_cx, |host, cx| host.editor.read(cx).is_composing()));
    let modifiers = test_cx.update(|_, cx| Modifiers::secondary_key(cx));
    test_cx.simulate_click(bounds.center(), modifiers);
    assert!(
        !events(test_cx, &host).iter().any(|event| matches!(
            event,
            EditorEvent::ReferenceJumpRequested(_) | EditorEvent::ReferenceActivated(_)
        )),
        "{:?}",
        events(test_cx, &host)
    );
}

#[gpui_kit::test]
fn focusing_a_reference_restores_the_cursor_and_the_chip_selection(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "@{linxiao} 推开木门。\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_chip_right(test_cx, "实体 林霄");
    let restored = host.update_in(test_cx, |host, window, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.focus_reference("@{linxiao}", window, cx)
        })
    });
    assert!(restored);
    assert_eq!(
        host.read_with(test_cx, |host, cx| host
            .editor
            .read(cx)
            .selected_source_text()),
        "@{linxiao}"
    );
}

#[gpui_kit::test]
fn focusing_a_reference_keeps_the_selected_occurrence_when_the_source_repeats(
    cx: &mut TestAppContext,
) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙 @{linxiao} 丙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = test_cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .filter(|snapshot| snapshot.label() == Some("实体 林霄"))
            .map(|snapshot| snapshot.bounds())
            .fold(
                None,
                |rightmost: Option<Bounds<Pixels>>, bounds| match rightmost {
                    Some(current) if current.left() >= bounds.left() => Some(current),
                    Some(_) | None => Some(bounds),
                },
            )
            .expect("second chip")
    });
    test_cx.simulate_click(bounds.center(), Modifiers::default());
    let restored = host.update_in(test_cx, |host, window, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.focus_reference("@{linxiao}", window, cx)
        })
    });
    assert!(restored);
    test_cx.simulate_input("x");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{linxiao} 乙 x 丙\n".to_string())
    );
}

#[gpui_kit::test]
fn reference_bounds_follow_the_clicked_occurrence(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙 @{linxiao} 丙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = test_cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .filter(|snapshot| snapshot.label() == Some("实体 林霄"))
            .map(|snapshot| snapshot.bounds())
            .fold(
                None,
                |rightmost: Option<Bounds<Pixels>>, bounds| match rightmost {
                    Some(current) if current.left() >= bounds.left() => Some(current),
                    Some(_) | None => Some(bounds),
                },
            )
            .expect("second chip")
    });
    test_cx.simulate_click(bounds.center(), Modifiers::default());
    let reference_bounds = host
        .read_with(test_cx, |host, cx| {
            host.editor.read(cx).reference_bounds_at_selection()
        })
        .expect("bounds at the clicked chip");
    assert!(
        reference_bounds.left() >= bounds.left() && reference_bounds.right() <= bounds.right(),
        "{reference_bounds:?} outside {bounds:?}"
    );
    assert!(
        reference_bounds.top() >= bounds.top() && reference_bounds.bottom() <= bounds.bottom(),
        "{reference_bounds:?} outside {bounds:?}"
    );
}

#[gpui_kit::test]
fn reference_bounds_stay_on_the_duplicate_that_wrapped_to_another_line(cx: &mut TestAppContext) {
    let mut source = String::from("开头");
    for _ in 0..60 {
        source.push('乙');
    }
    source.push_str(" @{linxiao} 中间");
    for _ in 0..60 {
        source.push('丙');
    }
    source.push_str(" @{linxiao} 结尾\n");
    let (host, test_cx) = mount(cx, &source);
    set_references(test_cx, &host, catalog());
    test_cx.simulate_resize(size(px(360.), px(600.)));
    draw(test_cx);
    let chips = test_cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .filter(|snapshot| snapshot.label() == Some("实体 林霄"))
            .map(|snapshot| snapshot.bounds())
            .collect::<Vec<_>>()
    });
    assert_eq!(chips.len(), 2, "{chips:?}");
    let first = chips
        .iter()
        .copied()
        .reduce(|left, right| {
            if left.top() <= right.top() {
                left
            } else {
                right
            }
        })
        .expect("first wrapped chip");
    let second = chips
        .iter()
        .copied()
        .reduce(|left, right| {
            if left.top() >= right.top() {
                left
            } else {
                right
            }
        })
        .expect("second wrapped chip");
    assert!(
        second.top() > first.top(),
        "{chips:?} should wrap onto two lines"
    );
    test_cx.simulate_click(second.center(), Modifiers::default());
    let reference_bounds = host
        .read_with(test_cx, |host, cx| {
            host.editor.read(cx).reference_bounds_at_selection()
        })
        .expect("bounds at the wrapped chip");
    assert!(
        reference_bounds.left() >= second.left() - px(1.)
            && reference_bounds.right() <= second.right() + px(1.),
        "{reference_bounds:?} outside {second:?}"
    );
    assert!(
        reference_bounds.top() >= second.top() - px(1.)
            && reference_bounds.bottom() <= second.bottom() + px(1.),
        "{reference_bounds:?} outside {second:?}"
    );
}

#[gpui_kit::test]
fn removing_the_tracked_reference_reports_no_bounds(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_chip_right(test_cx, "实体 林霄");
    let tracked = host
        .update(test_cx, |host, cx| {
            host.editor
                .update(cx, |editor, cx| editor.track_reference("@{linxiao}", cx))
        })
        .expect("reference tracked");
    draw(test_cx);
    assert!(tracked.get().is_some());
    test_cx.simulate_keystrokes("backspace");
    assert_eq!(source_text(test_cx, &host), "甲  乙\n");
    draw(test_cx);
    assert!(tracked.get().is_none(), "a removed chip reports no bounds");
}

#[gpui_kit::test]
fn revealing_a_source_range_lands_on_the_section_block(cx: &mut TestAppContext) {
    let source = "# 丙\n\n@{linxiao} 推开木门。\n";
    let (host, test_cx) = mount(cx, source);
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let start = source.find("@{linxiao}").expect("reference offset");
    let revealed = host.update_in(test_cx, |host, window, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.reveal_source_range(start..start + 1, window, cx)
        })
    });
    assert!(revealed);
    let text = host.read_with(test_cx, |host, cx| {
        host.editor
            .read(cx)
            .caret_source()
            .map(|caret| caret.text().to_owned())
    });
    assert_eq!(text.as_deref(), Some("@{linxiao} 推开木门。"));
}

#[gpui_kit::test]
fn heading_anchor_stays_last_when_a_following_paragraph_merges(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "## 标题 {#s01}\n\n正文\n");
    draw(test_cx);
    click_left(test_cx, "正文");
    test_cx.simulate_keystrokes("backspace");
    let edited = edited_source(test_cx, &host).expect("document edited");
    assert_eq!(edited, "## 标题 正文 {#s01}\n");
    assert_eq!(edited.matches("{#s01}").count(), 1);
}

#[gpui_kit::test]
fn source_toggle_round_trips_the_heading_anchor_bytes(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "## 客栈初遇 {#s01}\n\n正文\n");
    draw(test_cx);
    let original = source_text(test_cx, &host);
    for _ in 0..2 {
        host.update_in(test_cx, |host, window, cx| {
            host.editor
                .update(cx, |editor, cx| editor.toggle_source_mode(window, cx));
        });
    }
    assert_eq!(source_text(test_cx, &host), original);
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn undo_keeps_the_caret_outside_a_restored_chip(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_right(test_cx, "甲 ");
    test_cx.simulate_keystrokes("delete");
    test_cx.simulate_keystrokes(&command("z"));
    test_cx.simulate_input("x");
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 x@{linxiao} 乙\n".to_string())
    );
}

#[gpui_kit::test]
fn caret_source_reports_the_leaf_text_and_offset(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_right(test_cx, "甲 ");
    let caret = host
        .read_with(test_cx, |host, cx| host.editor.read(cx).caret_source())
        .expect("caret source");
    assert_eq!(caret.text(), "甲 @{linxiao} 乙");
    assert_eq!(caret.offset(), 4);
    assert!(!caret.in_code());
}

#[gpui_kit::test]
fn caret_source_marks_code_blocks(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "```\n@{lin\n```\n");
    draw(test_cx);
    click_left(test_cx, "@{lin");
    let caret = host
        .read_with(test_cx, |host, cx| host.editor.read(cx).caret_source())
        .expect("caret source");
    assert!(caret.in_code());
}

#[gpui_kit::test]
fn caret_source_marks_inline_code(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "前 `@{lin` 后\n");
    draw(test_cx);
    let bounds = text_bounds_containing(test_cx, "@{lin");
    test_cx.simulate_click(
        point(bounds.left() + px(0.5), bounds.center().y),
        Modifiers::default(),
    );
    let caret = host
        .read_with(test_cx, |host, cx| host.editor.read(cx).caret_source())
        .expect("caret source");
    assert!(caret.in_code());
}

#[gpui_kit::test]
fn replacing_the_caret_source_range_keeps_the_reference_whole(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{lin\n");
    draw(test_cx);
    click_left(test_cx, "甲 @{lin");
    for _ in 0..4 {
        test_cx.simulate_keystrokes("right");
    }
    host.update_in(test_cx, |host, window, cx| {
        host.editor
            .update(cx, |editor, cx| {
                editor.replace_caret_source_range(4..9, "@{linxiao}", window, cx)
            })
            .expect("reference inserted");
    });
    assert_eq!(
        edited_source(test_cx, &host),
        Some("甲 @{linxiao}\n".to_string())
    );
}

#[gpui_kit::test]
fn tracking_a_reference_follows_scrolling_and_stops_when_it_leaves_view(cx: &mut TestAppContext) {
    let mut source = String::from("@{linxiao} 推开木门。\n\n");
    for index in 0..80 {
        source.push_str(&format!("第{index}段。\n\n"));
    }
    let (host, test_cx) = mount(cx, &source);
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = chip_bounds(test_cx, "实体 林霄");
    test_cx.simulate_click(bounds.center(), Modifiers::default());
    let tracked = host
        .update(test_cx, |host, cx| {
            host.editor
                .update(cx, |editor, cx| editor.track_reference("@{linxiao}", cx))
        })
        .expect("reference tracked");
    draw(test_cx);
    let initial = tracked.get().expect("tracked bounds after layout");
    test_cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-12.))),
        ..Default::default()
    });
    draw(test_cx);
    let scrolled = tracked.get().expect("tracked bounds after scrolling");
    assert!(
        scrolled.top() < initial.top(),
        "{scrolled:?} should sit above {initial:?}"
    );
    test_cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-4000.))),
        ..Default::default()
    });
    draw(test_cx);
    assert!(
        tracked.get().is_none(),
        "a chip outside the viewport reports no bounds"
    );
    host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.clear_tracked_reference(cx));
    });
    test_cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(4000.))),
        ..Default::default()
    });
    draw(test_cx);
    assert!(
        tracked.get().is_none(),
        "clearing the tracked reference stops reporting bounds"
    );
}

#[gpui_kit::test]
fn tracking_reports_bound_changes_only_while_a_reference_is_tracked(cx: &mut TestAppContext) {
    let mut source = String::from("@{linxiao} 推开木门。\n\n");
    for index in 0..80 {
        source.push_str(&format!("第{index}段。\n\n"));
    }
    let (host, test_cx) = mount(cx, &source);
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = chip_bounds(test_cx, "实体 林霄");
    test_cx.simulate_click(bounds.center(), Modifiers::default());
    let tracked = host
        .update(test_cx, |host, cx| {
            host.editor
                .update(cx, |editor, cx| editor.track_reference("@{linxiao}", cx))
        })
        .expect("reference tracked");
    draw(test_cx);
    let changes = Rc::new(Cell::new(0));
    let counter = changes.clone();
    tracked.on_change(move |_| counter.set(counter.get() + 1));
    let settled = changes.get();
    draw(test_cx);
    assert_eq!(changes.get(), settled, "an unchanged frame stays quiet");
    test_cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-12.))),
        ..Default::default()
    });
    draw(test_cx);
    assert!(changes.get() > settled, "scrolling reports new bounds");
    let scrolled = changes.get();
    host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.clear_tracked_reference(cx));
    });
    assert!(changes.get() > scrolled, "clearing reports the loss");
}

#[gpui_kit::test]
fn tracking_follows_an_edit_above_the_reference(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "开头 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = chip_bounds(test_cx, "实体 林霄");
    test_cx.simulate_click(bounds.center(), Modifiers::default());
    let tracked = host
        .update(test_cx, |host, cx| {
            host.editor
                .update(cx, |editor, cx| editor.track_reference("@{linxiao}", cx))
        })
        .expect("reference tracked");
    draw(test_cx);
    let initial = tracked.get().expect("tracked bounds");
    test_cx.simulate_keystrokes("home");
    test_cx.simulate_keystrokes("新段落");
    test_cx.simulate_keystrokes("enter");
    draw(test_cx);
    let moved = tracked
        .get()
        .expect("editing above the reference keeps it tracked");
    assert!(
        moved.top() > initial.top(),
        "{moved:?} should move below {initial:?}"
    );
}

#[gpui_kit::test]
fn focusing_without_reveal_prefers_the_tracked_duplicate(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙 @{linxiao} 丙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let chips = test_cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .filter(|snapshot| snapshot.label() == Some("实体 林霄"))
            .map(|snapshot| snapshot.bounds())
            .collect::<Vec<_>>()
    });
    let second = chips
        .iter()
        .max_by_key(|bounds| bounds.left())
        .copied()
        .expect("two rendered chips");
    test_cx.simulate_click(second.center(), Modifiers::default());
    host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.track_reference("@{linxiao}", cx))
            .expect("reference tracked");
    });
    let first = chips
        .iter()
        .min_by_key(|bounds| bounds.left())
        .copied()
        .expect("two rendered chips");
    test_cx.simulate_click(first.center(), Modifiers::default());
    host.update_in(test_cx, |host, window, cx| {
        host.editor.update(cx, |editor, cx| {
            assert!(editor.focus_reference_without_reveal("@{linxiao}", window, cx));
        });
    });
    let bounds = host
        .read_with(test_cx, |host, cx| {
            host.editor.read(cx).reference_bounds_at_selection()
        })
        .expect("selection bounds");
    let bounds_center = bounds.center();
    let second_center = second.center();
    assert!(
        (bounds_center.x - second_center.x).abs() <= px(2.)
            && (bounds_center.y - second_center.y).abs() <= px(2.),
        "{bounds:?} should settle on the tracked chip {second:?}"
    );
}

#[gpui_kit::test]
fn setting_the_source_text_stops_tracking_the_old_reference(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let bounds = chip_bounds(test_cx, "实体 林霄");
    test_cx.simulate_click(bounds.center(), Modifiers::default());
    let tracked = host
        .update(test_cx, |host, cx| {
            host.editor
                .update(cx, |editor, cx| editor.track_reference("@{linxiao}", cx))
        })
        .expect("reference tracked");
    draw(test_cx);
    assert!(tracked.get().is_some());
    host.update_in(test_cx, |host, window, cx| {
        host.editor.update(cx, |editor, cx| {
            editor
                .set_source_text("新内容\n", window, cx)
                .expect("source replaced");
        });
    });
    draw(test_cx);
    assert!(tracked.get().is_none());
}

#[gpui_kit::test]
fn setting_the_source_text_rebuilds_the_document(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "旧内容\n");
    draw(test_cx);
    host.update_in(test_cx, |host, window, cx| {
        host.editor
            .update(cx, |editor, cx| {
                editor.set_source_text("新内容\n", window, cx)
            })
            .expect("source replaced");
    });
    assert_eq!(source_text(test_cx, &host), "新内容\n");
    assert!(
        events(test_cx, &host)
            .iter()
            .any(|event| event == &EditorEvent::Changed)
    );
}

#[gpui_kit::test]
fn caret_window_bounds_track_the_caret_after_layout(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 乙\n");
    draw(test_cx);
    click_left(test_cx, "甲 乙");
    draw(test_cx);
    let first = host
        .read_with(test_cx, |host, cx| {
            host.editor.read(cx).caret_window_bounds()
        })
        .expect("caret measured");
    assert!(first.size.height > px(0.));
    click_right(test_cx, "甲 乙");
    draw(test_cx);
    let second = host
        .read_with(test_cx, |host, cx| {
            host.editor.read(cx).caret_window_bounds()
        })
        .expect("caret measured");
    assert!(
        second.left() > first.left(),
        "{second:?} should follow the caret past {first:?}"
    );
}

#[gpui_kit::test]
fn the_reference_at_the_caret_is_active_until_the_caret_leaves(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    click_right(test_cx, "甲 ");
    assert_eq!(
        host.read_with(test_cx, |host, cx| host
            .editor
            .read(cx)
            .active_reference_source()),
        Some("@{linxiao}".to_string())
    );
    let bounds = text_bounds_containing(test_cx, "乙");
    test_cx.simulate_click(
        point(bounds.right() - px(0.5), bounds.center().y),
        Modifiers::default(),
    );
    assert_eq!(
        host.read_with(test_cx, |host, cx| host
            .editor
            .read(cx)
            .active_reference_source()),
        None
    );
}

#[gpui_kit::test]
fn focusing_a_reference_marks_its_chip_active(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "甲 @{linxiao} 乙\n");
    set_references(test_cx, &host, catalog());
    draw(test_cx);
    let focused = host.update_in(test_cx, |host, window, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.focus_reference("@{linxiao}", window, cx)
        })
    });
    assert!(focused);
    assert_eq!(
        host.read_with(test_cx, |host, cx| host
            .editor
            .read(cx)
            .active_reference_source()),
        Some("@{linxiao}".to_string())
    );
}

#[gpui_kit::test]
fn a_captured_mention_range_replaces_after_the_caret_and_focus_move(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "hello @li\n\nworld\n");
    draw(test_cx);
    click_right_containing(test_cx, "hello @li");
    let capture = host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, _| editor.capture_source_range_at_caret(6..9))
    });
    click_left_containing(test_cx, "world");
    test_cx.update(|window, cx| window.blur(cx));
    let applied = host.update_in(test_cx, |host, window, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.replace_captured_source_range(capture, "@{linxiao}", window, cx)
        })
    });
    assert_eq!(applied, Ok(true));
    assert_eq!(source_text(test_cx, &host), "hello @{linxiao}\n\nworld\n");
}

#[gpui_kit::test]
fn accepting_a_captured_mention_during_composition_leaves_it_alone(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    click_right(test_cx, "ab");
    let capture = host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, _| editor.capture_source_range_at_caret(0..2))
    });
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "n", Some(1..1), cx);
    });
    assert!(host.read_with(test_cx, |host, cx| host.editor.read(cx).is_composing()));
    let applied = host.update_in(test_cx, |host, window, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.replace_captured_source_range(capture, "你", window, cx)
        })
    });
    assert_eq!(applied, Ok(false));
    assert!(host.read_with(test_cx, |host, cx| host.editor.read(cx).is_composing()));
    assert_eq!(edited_source(test_cx, &host), None);
    with_input(test_cx, &host, |input, cx| input.commit_text("你", cx));
    assert_eq!(edited_source(test_cx, &host), Some("ab你\n".to_string()));
}
