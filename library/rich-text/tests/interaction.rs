extern crate gpui_kit as gpui;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::base::test_support::texts;
use gpui::{
    Bounds, ClipboardEntry, ClipboardItem, Context, Entity, ExternalPaths, FileDropEvent, Image,
    IntoElement, Modifiers, Pixels, Render, TestAppContext, VisualTestContext, Window, point, px,
};
use rich_text::{EditError, EditorCommand, EditorEvent, RichTextEditor};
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

fn mount<'a>(
    cx: &'a mut TestAppContext,
    source: &str,
) -> (Entity<Host>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    });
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

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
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

fn click_text(cx: &mut VisualTestContext, needle: &str, x_offset: Pixels, modifiers: Modifiers) {
    let bounds = text_bounds(cx, needle);
    cx.simulate_click(
        point(bounds.left() + x_offset, bounds.center().y),
        modifiers,
    );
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

fn events(cx: &mut VisualTestContext, host: &Entity<Host>) -> Vec<EditorEvent> {
    cx.update(|_, cx| host.read(cx).events.borrow().clone())
}

fn execute(
    cx: &mut VisualTestContext,
    host: &Entity<Host>,
    command: EditorCommand,
) -> Result<(), EditError> {
    cx.update(|window, cx| {
        let editor = host.read(cx).editor.clone();
        editor.update(cx, |editor, cx| editor.execute(command, window, cx))
    })
}

fn insert_pasted(
    cx: &mut VisualTestContext,
    host: &Entity<Host>,
    text: &str,
) -> Result<(), EditError> {
    cx.update(|window, cx| {
        let editor = host.read(cx).editor.clone();
        editor.update(cx, |editor, cx| editor.insert_pasted_text(text, window, cx))
    })
}

fn set_read_only(cx: &mut VisualTestContext, host: &Entity<Host>) {
    host.update(cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.set_read_only(true, cx);
        })
    });
}

fn set_clipboard_text(cx: &mut VisualTestContext, text: &str) {
    cx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    });
}

fn set_clipboard_paths(cx: &mut VisualTestContext, paths: Vec<PathBuf>) {
    let item = ClipboardItem {
        entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
            paths.into_iter().collect(),
        ))],
    };
    cx.update(|_, cx| cx.write_to_clipboard(item));
}

fn command_key(key: &str) -> String {
    format!(
        "{}-{key}",
        if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        }
    )
}

fn secondary(cx: &mut VisualTestContext) -> Modifiers {
    cx.update(|_, cx| Modifiers::secondary_key(cx))
}

#[gpui_kit::test]
fn secondary_click_on_link_emits_link_activated(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "见 [说明](../docs/a.md)\n");
    draw(test_cx);
    let modifiers = secondary(test_cx);
    click_text(test_cx, "见 说明", px(30.), modifiers);
    assert_eq!(
        events(test_cx, &host),
        vec![EditorEvent::LinkActivated("../docs/a.md".to_string())]
    );
}

#[gpui_kit::test]
fn plain_click_on_link_places_caret(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "见 [说明](../docs/a.md)\n");
    draw(test_cx);
    click_text(test_cx, "见 说明", px(20.), Modifiers::default());
    assert!(events(test_cx, &host).is_empty());
    execute(test_cx, &host, EditorCommand::InsertText("x".to_string())).expect("text inserts");
    let source = edited_source(test_cx, &host).unwrap_or_default();
    assert!(source.contains("x说明"), "{source}");
    assert!(source.contains("(../docs/a.md)"), "{source}");
}

#[gpui_kit::test]
fn read_only_click_on_link_emits_link_activated(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "见 [说明](../docs/a.md)\n");
    set_read_only(test_cx, &host);
    draw(test_cx);
    click_text(test_cx, "见 说明", px(30.), Modifiers::default());
    assert_eq!(
        events(test_cx, &host),
        vec![EditorEvent::LinkActivated("../docs/a.md".to_string())]
    );
}

#[gpui_kit::test]
fn images_render_as_placeholder_and_emit_image_requested_once(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "![x](pic.png)\n");
    draw(test_cx);
    assert_eq!(
        events(test_cx, &host),
        vec![EditorEvent::ImageRequested("pic.png".to_string())]
    );
    draw(test_cx);
    assert_eq!(
        events(test_cx, &host),
        vec![EditorEvent::ImageRequested("pic.png".to_string())]
    );
    host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.provide_image("pic.png", Arc::new(Image::empty()), cx);
        })
    });
    draw(test_cx);
    assert_eq!(
        events(test_cx, &host),
        vec![EditorEvent::ImageRequested("pic.png".to_string())]
    );
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn task_checkbox_click_toggles_and_undoes(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "- [ ] 任务\n");
    draw(test_cx);
    let bounds = text_bounds(test_cx, "任务");
    test_cx.simulate_click(
        point(bounds.left() - px(20.), bounds.center().y),
        Modifiers::default(),
    );
    let source = edited_source(test_cx, &host).unwrap_or_default();
    assert!(source.contains("- [x] 任务"), "{source}");
    test_cx.simulate_keystrokes(&command_key("z"));
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn paste_emits_paste_requested_and_host_inserts_blocks(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "start\n");
    draw(test_cx);
    click_text(test_cx, "start", px(60.), Modifiers::default());
    set_clipboard_text(test_cx, "# 标题\n\n第一段\n\n第二段");
    test_cx.simulate_keystrokes(&command_key("v"));
    let pasted = match events(test_cx, &host).as_slice() {
        [EditorEvent::PasteRequested { text, paths }] => {
            assert!(paths.is_empty());
            text.clone().expect("text pasted")
        }
        other => panic!("unexpected events: {other:?}"),
    };
    execute(test_cx, &host, EditorCommand::InsertMarkdown(pasted)).expect("paste inserts");
    let source = edited_source(test_cx, &host).unwrap_or_default();
    assert!(source.contains("# 标题\n\n第一段\n\n第二段"), "{source}");
}

#[gpui_kit::test]
fn paste_in_code_block_host_inserts_plain_text(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "```\ncode\n```\n");
    draw(test_cx);
    click_text(test_cx, "code", px(0.5), Modifiers::default());
    set_clipboard_text(test_cx, "a\nb");
    test_cx.simulate_keystrokes(&command_key("v"));
    let pasted = match events(test_cx, &host).as_slice() {
        [EditorEvent::PasteRequested { text, paths }] => {
            assert!(paths.is_empty());
            text.clone().expect("text pasted")
        }
        other => panic!("unexpected events: {other:?}"),
    };
    execute(test_cx, &host, EditorCommand::InsertText(pasted)).expect("paste inserts");
    let source = edited_source(test_cx, &host).unwrap_or_default();
    assert!(source.contains("a\nbcode"), "{source}");
}

#[gpui_kit::test]
fn insert_pasted_text_parses_markdown_in_a_paragraph(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "start\n");
    draw(test_cx);
    click_text(test_cx, "start", px(60.), Modifiers::default());
    insert_pasted(test_cx, &host, "# 标题\n\n第一段").expect("paste inserts");
    let source = edited_source(test_cx, &host).unwrap_or_default();
    assert!(source.contains("# 标题\n\n第一段"), "{source}");
}

#[gpui_kit::test]
fn insert_pasted_text_keeps_a_code_block_plain(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "```\ncode\n```\n");
    draw(test_cx);
    click_text(test_cx, "code", px(0.5), Modifiers::default());
    insert_pasted(test_cx, &host, "a\nb").expect("paste inserts");
    let source = edited_source(test_cx, &host).unwrap_or_default();
    assert!(source.contains("a\nbcode"), "{source}");
    assert_eq!(source.matches("```").count(), 2, "{source}");
}

#[gpui_kit::test]
fn insert_pasted_text_is_ignored_in_read_only_mode(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "start\n");
    set_read_only(test_cx, &host);
    draw(test_cx);
    click_text(test_cx, "start", px(60.), Modifiers::default());
    insert_pasted(test_cx, &host, "paste").expect("read only paste is a no-op");
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn paste_with_image_only_reports_paths(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "start\n");
    draw(test_cx);
    click_text(test_cx, "start", px(60.), Modifiers::default());
    let path = PathBuf::from("/tmp/only-image.png");
    set_clipboard_paths(test_cx, vec![path.clone()]);
    test_cx.simulate_keystrokes(&command_key("v"));
    assert_eq!(
        events(test_cx, &host),
        vec![EditorEvent::PasteRequested {
            text: None,
            paths: vec![path],
        }]
    );
}

#[gpui_kit::test]
fn paste_is_ignored_in_read_only_mode(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "start\n");
    set_read_only(test_cx, &host);
    draw(test_cx);
    click_text(test_cx, "start", px(60.), Modifiers::default());
    set_clipboard_text(test_cx, "paste");
    test_cx.simulate_keystrokes(&command_key("v"));
    assert!(events(test_cx, &host).is_empty());
}

#[gpui_kit::test]
fn file_drop_emits_paste_requested_with_paths(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "start\n");
    draw(test_cx);
    let path = PathBuf::from("/tmp/dropped.png");
    let position = text_bounds(test_cx, "start").center();
    test_cx.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(vec![path.clone()].into()),
    });
    test_cx.simulate_event(FileDropEvent::Submit { position });
    assert_eq!(
        events(test_cx, &host),
        vec![EditorEvent::PasteRequested {
            text: None,
            paths: vec![path],
        }]
    );
}
