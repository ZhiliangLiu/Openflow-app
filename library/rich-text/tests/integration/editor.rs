extern crate gpui_kit as gpui;

use std::cell::RefCell;
use std::rc::Rc;

use gpui::base::test_support::texts;
use gpui::test::TestWindowExt as _;
use gpui::{
    App, Bounds, Context, Entity, IntoElement, Modifiers, Pixels, Render, Role, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
use rich_text::{BlockStyle, EditError, EditorCommand, EditorEvent, RichTextEditor, TextAlignment};
use theme::{ThemePreference, ThemeRegistry};

const README: &str = include_str!("../fixtures/readme-mixed-html.md");
const DOCS_README: &str = include_str!("../fixtures/docs-readme.md");
const TASK_LIST: &str = include_str!("../fixtures/task-list-and-table.md");
const COMPLEX_TABLE: &str = include_str!("../fixtures/complex-html-table.md");

struct Host {
    editor: Entity<RichTextEditor>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.editor.clone()
    }
}

struct Attempt {
    result: Result<Entity<RichTextEditor>, EditError>,
}

impl Render for Attempt {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match &self.result {
            Ok(editor) => editor.clone().into_any_element(),
            Err(_) => div().into_any_element(),
        }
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

fn mount_without_theme<'a>(
    cx: &'a mut TestAppContext,
    source: &str,
) -> (Entity<Host>, &'a mut VisualTestContext) {
    cx.update(gpui::init);
    cx.add_window_view(|window, cx| Host {
        editor: RichTextEditor::open(source, window, cx).expect("fixture opens"),
    })
}

fn open_attempt(
    cx: &mut TestAppContext,
    source: &str,
) -> Result<Entity<RichTextEditor>, EditError> {
    cx.update(install_theme);
    let (attempt, test_cx) = cx.add_window_view(|window, cx| Attempt {
        result: RichTextEditor::open(source, window, cx),
    });
    test_cx.update(|_, cx| attempt.read(cx).result.clone())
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

fn click_end(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds(cx, needle);
    cx.simulate_click(
        point(bounds.right() - px(0.5), bounds.center().y),
        Modifiers::default(),
    );
}

fn click_start(cx: &mut VisualTestContext, needle: &str) {
    let bounds = text_bounds(cx, needle);
    cx.simulate_click(
        point(bounds.left() + px(0.5), bounds.center().y),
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

fn subscribe(
    cx: &mut VisualTestContext,
    host: &Entity<Host>,
) -> (Rc<RefCell<Vec<EditorEvent>>>, gpui::Subscription) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let editor = cx.update(|_, cx| host.read(cx).editor.clone());
    let subscription = host.update(cx, |_, cx| {
        cx.subscribe(&editor, move |_, _, event: &EditorEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
    });
    (events, subscription)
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

#[gpui_kit::test]
fn opening_without_edits_reports_no_edited_source(cx: &mut TestAppContext) {
    for source in [README, DOCS_README, TASK_LIST] {
        match open_attempt(cx, source) {
            Ok(editor) => assert_eq!(
                cx.update(|cx| editor.read(cx).edited_source().map(str::to_string)),
                None
            ),
            Err(error) => assert_eq!(error, EditError::UnsupportedStructure),
        }
    }
    let editor = open_attempt(cx, COMPLEX_TABLE).expect("legacy table opens");
    assert_eq!(
        cx.update(|cx| editor.read(cx).edited_source().map(str::to_string)),
        None
    );
}

#[gpui_kit::test]
fn open_refuses_unparseable_html_table(cx: &mut TestAppContext) {
    assert_eq!(
        open_attempt(
            cx,
            "<table><tr><td><table><tr><td>x</td></tr></table></td></tr></table>\n"
        ),
        Err(EditError::UnsupportedStructure)
    );
}

#[gpui_kit::test]
fn backspace_emits_changed_and_updates_edited_source(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "# Title\n\nHello\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_end(test_cx, "Hello");
    test_cx.simulate_keystrokes("backspace");
    assert_eq!(&*events.borrow(), &[EditorEvent::Changed]);
    assert_eq!(
        edited_source(test_cx, &host),
        Some("# Title\n\nHell\n".to_string())
    );
}

#[gpui_kit::test]
fn undo_to_original_emits_changed_and_clears_edited_source(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "Hello\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_end(test_cx, "Hello");
    test_cx.simulate_keystrokes("backspace");
    assert!(edited_source(test_cx, &host).is_some());
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(edited_source(test_cx, &host), None);
    assert_eq!(
        &*events.borrow(),
        &[EditorEvent::Changed, EditorEvent::Changed]
    );
}

#[gpui_kit::test]
fn noop_commands_emit_no_changed_event(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "abc\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_end(test_cx, "abc");
    execute(
        test_cx,
        &host,
        EditorCommand::SetBlockType(BlockStyle::Paragraph),
    )
    .expect("paragraph command applies");
    execute(
        test_cx,
        &host,
        EditorCommand::SetAlignment(Some(TextAlignment::Left)),
    )
    .expect("alignment command applies");
    execute(test_cx, &host, EditorCommand::InsertText(String::new()))
        .expect("empty insert applies");
    assert!(events.borrow().is_empty());
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn shift_arrow_extends_selection_across_blocks(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "abc\n\ndef\n");
    draw(test_cx);
    click_end(test_cx, "abc");
    test_cx.simulate_keystrokes("shift-right shift-right");
    test_cx.simulate_keystrokes(&command("c"));
    let copied = test_cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap_or_default();
    assert_eq!(copied, "d");
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn read_only_keeps_selection_and_copy(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "Hello\n");
    host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.set_read_only(true, cx);
        })
    });
    draw(test_cx);
    click_start(test_cx, "Hello");
    test_cx.simulate_keystrokes("shift-right shift-right shift-right shift-right shift-right");
    test_cx.simulate_keystrokes(&command("c"));
    let copied = test_cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap_or_default();
    assert_eq!(copied, "Hello");
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn typing_keys_are_ignored_in_read_only_mode(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "Hello\n");
    host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.set_read_only(true, cx);
        })
    });
    draw(test_cx);
    click_end(test_cx, "Hello");
    test_cx.simulate_input("x");
    test_cx.simulate_keystrokes("backspace");
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn mod_b_toggles_bold_on_selection(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "Hello\n");
    draw(test_cx);
    click_start(test_cx, "Hello");
    test_cx.simulate_keystrokes("shift-right shift-right shift-right shift-right shift-right");
    test_cx.simulate_keystrokes(&command("b"));
    assert_eq!(
        edited_source(test_cx, &host),
        Some("**Hello**\n".to_string())
    );
}

#[gpui_kit::test]
fn find_and_replace_all_update_edited_source(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "Hello hello\n");
    draw(test_cx);
    let summary = host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.find("hello", false, true, cx))
    });
    assert_eq!(summary.matches, 2);
    assert_eq!(summary.current, Some(0));
    assert_eq!(edited_source(test_cx, &host), None);
    let replaced = host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.replace_all("hello", "hi", false, cx)
        })
    });
    assert_eq!(replaced.map(|summary| summary.replaced), Ok(2));
    assert_eq!(edited_source(test_cx, &host), Some("hi hi\n".to_string()));
}

#[gpui_kit::test]
fn render_without_app_theme_uses_builtin_fallback(cx: &mut TestAppContext) {
    let (host, test_cx) = mount_without_theme(cx, "Hello\n");
    draw(test_cx);
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn editor_root_exposes_multiline_text_role(cx: &mut TestAppContext) {
    let (_host, test_cx) = mount(cx, "Hello\n");
    draw(test_cx);
    let snapshot = test_cx.update(|window, _| window.find("rich-text-editor"));
    assert_eq!(snapshot.role(), Some(Role::MultilineTextInput));
}
