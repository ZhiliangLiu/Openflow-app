extern crate gpui_kit as gpui;

use std::cell::RefCell;
use std::rc::Rc;

use gpui::base::test_support::texts;
use gpui::test::{TestInput, TestWindowExt as _};
use gpui::{
    App, Bounds, Context, ElementInputHandler, Entity, InputHandler as _, IntoElement, Modifiers,
    Pixels, Render, TestAppContext, VisualTestContext, Window, point, px,
};
use rich_text::{EditorEvent, RichTextEditor};
use theme::{ThemePreference, ThemeRegistry};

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
    host: &Entity<Host>,
    step: impl FnOnce(&mut ElementInputHandler<RichTextEditor>, &mut Window, &mut App) -> R,
) -> R {
    cx.update(|window, cx| {
        let editor = host.read(cx).editor.clone();
        let bounds = window.find("rich-text-editor").bounds();
        let mut handler = ElementInputHandler::new(bounds, editor);
        step(&mut handler, window, cx)
    })
}

fn caret_bounds(cx: &mut VisualTestContext, host: &Entity<Host>) -> Bounds<Pixels> {
    host.read_with(cx, |host, cx| host.editor.read(cx).caret_window_bounds())
        .expect("caret measured")
}

fn range_bounds(
    cx: &mut VisualTestContext,
    host: &Entity<Host>,
    range: std::ops::Range<usize>,
) -> Bounds<Pixels> {
    with_handler(cx, host, |handler, window, cx| {
        handler.bounds_for_range(range, window, cx)
    })
    .expect("range measured")
}

#[gpui_kit::test]
fn composition_start_and_update_do_not_mark_edited(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_end(test_cx, "ab");
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "n", Some(1..1), cx);
        input.compose_text(None, "ni", Some(2..2), cx);
    });
    assert!(events.borrow().is_empty());
    assert_eq!(edited_source(test_cx, &host), None);
    assert_eq!(
        with_input(test_cx, &host, |input, cx| input.marked_text_range(cx)),
        Some(2..4)
    );
    let selected = with_input(test_cx, &host, |input, cx| input.selected_text_range(cx));
    assert_eq!(selected.map(|selection| selection.range), Some(4..4));
}

#[gpui_kit::test]
fn composition_cancel_restores_original(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_end(test_cx, "ab");
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "n", None, cx);
        input.compose_text(None, "", None, cx);
    });
    assert!(events.borrow().is_empty());
    assert_eq!(edited_source(test_cx, &host), None);
    assert_eq!(
        with_input(test_cx, &host, |input, cx| input.marked_text_range(cx)),
        None
    );
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..2, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("ab"));
}

#[gpui_kit::test]
fn composition_commit_forms_one_undo_step(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_end(test_cx, "ab");
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "n", Some(1..1), cx);
        input.compose_text(None, "ni", Some(2..2), cx);
        input.commit_text("你", cx);
    });
    assert_eq!(&*events.borrow(), &[EditorEvent::Changed]);
    assert_eq!(edited_source(test_cx, &host), Some("ab你\n".to_string()));
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(edited_source(test_cx, &host), None);
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..2, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("ab"));
}

#[gpui_kit::test]
fn composition_ranges_use_utf16(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab🦀cd\n");
    draw(test_cx);
    click_end(test_cx, "ab🦀cd");
    let selected = with_handler(test_cx, &host, |handler, window, cx| {
        handler.selected_text_range(false, window, cx)
    });
    assert_eq!(selected.map(|selection| selection.range), Some(6..6));
    let (text, adjusted) = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        let text = handler.text_for_range(1..3, &mut adjusted, window, cx);
        (text, adjusted)
    });
    assert_eq!(text.as_deref(), Some("b🦀"));
    assert_eq!(adjusted, Some(1..4));
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "🦀", Some(2..2), cx);
    });
    assert_eq!(
        with_input(test_cx, &host, |input, cx| input.marked_text_range(cx)),
        Some(6..8)
    );
    let selected = with_input(test_cx, &host, |input, cx| input.selected_text_range(cx));
    assert_eq!(selected.map(|selection| selection.range), Some(8..8));
    with_input(test_cx, &host, |input, cx| input.commit_text("に", cx));
    assert_eq!(
        edited_source(test_cx, &host),
        Some("ab🦀cdに\n".to_string())
    );
    with_handler(test_cx, &host, |handler, window, cx| {
        handler.replace_and_mark_text_in_range(Some(2..4), "X", None, window, cx);
        window.render_frame(cx);
    });
    assert_eq!(
        with_input(test_cx, &host, |input, cx| input.marked_text_range(cx)),
        Some(2..3)
    );
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "", None, cx);
    });
    assert_eq!(
        edited_source(test_cx, &host),
        Some("ab🦀cdに\n".to_string())
    );
}

#[gpui_kit::test]
fn composition_replacing_selected_text_restores_on_cancel(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "abc\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_start(test_cx, "abc");
    test_cx.simulate_keystrokes("right shift-right shift-right");
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "n", None, cx);
    });
    assert_eq!(
        with_input(test_cx, &host, |input, cx| input.marked_text_range(cx)),
        Some(1..2)
    );
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..2, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("an"));
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "", None, cx);
    });
    assert!(events.borrow().is_empty());
    assert_eq!(edited_source(test_cx, &host), None);
    assert_eq!(
        with_input(test_cx, &host, |input, cx| input.marked_text_range(cx)),
        None
    );
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..3, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("abc"));
}

#[gpui_kit::test]
fn composition_over_cross_block_selection_does_not_delete_before_commit(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n\ncd\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_start(test_cx, "ab");
    test_cx.simulate_keystrokes("shift-right shift-right shift-right shift-right");
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "x", None, cx);
    });
    assert!(events.borrow().is_empty());
    assert_eq!(edited_source(test_cx, &host), None);
    assert_eq!(
        with_input(test_cx, &host, |input, cx| input.marked_text_range(cx)),
        Some(0..1)
    );
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..3, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("xab"));
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "", None, cx);
    });
    assert!(events.borrow().is_empty());
    assert_eq!(edited_source(test_cx, &host), None);
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..2, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("ab"));
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "x", None, cx);
        input.commit_text("你", cx);
    });
    assert_eq!(&*events.borrow(), &[EditorEvent::Changed]);
    assert_eq!(
        edited_source(test_cx, &host),
        Some("你ab\n\ncd\n".to_string())
    );
}

#[gpui_kit::test]
fn composition_shows_preedit_in_task_list_and_table(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "- [ ] 任务\n");
    draw(test_cx);
    click_end(test_cx, "任务");
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "x", None, cx);
    });
    draw(test_cx);
    let rendered: Vec<String> = test_cx.update(|window, _| {
        texts(window)
            .into_iter()
            .map(|snapshot| snapshot.text().to_string())
            .collect()
    });
    assert!(
        rendered.iter().any(|text| text.contains("任务x")),
        "{rendered:?}"
    );
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "", None, cx);
    });

    let (host, test_cx) = mount(cx, include_str!("../fixtures/complex-html-table.md"));
    draw(test_cx);
    click_end(test_cx, "固定");
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "x", None, cx);
    });
    draw(test_cx);
    let rendered: Vec<String> = test_cx.update(|window, _| {
        texts(window)
            .into_iter()
            .map(|snapshot| snapshot.text().to_string())
            .collect()
    });
    assert!(
        rendered.iter().any(|text| text.contains("固定x")),
        "{rendered:?}"
    );
}

#[gpui_kit::test]
fn unmark_keeps_preedit_text(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_end(test_cx, "ab");
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "n", None, cx);
        input.compose_text(None, "ni", None, cx);
        input.unmark_text(cx);
    });
    assert_eq!(&*events.borrow(), &[EditorEvent::Changed]);
    assert_eq!(edited_source(test_cx, &host), Some("abni\n".to_string()));
    assert_eq!(
        with_input(test_cx, &host, |input, cx| input.marked_text_range(cx)),
        None
    );
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..4, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("abni"));
    let selected = with_handler(test_cx, &host, |handler, window, cx| {
        handler.selected_text_range(false, window, cx)
    });
    assert_eq!(selected.map(|selection| selection.range), Some(4..4));
}

#[gpui_kit::test]
fn bounds_for_marked_range_returns_window_rect(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    click_end(test_cx, "ab");
    let editor_bounds = test_cx.update(|window, _| window.find("rich-text-editor").bounds());
    let rect = with_handler(test_cx, &host, |handler, window, cx| {
        handler.replace_and_mark_text_in_range(None, "ni", Some(2..2), window, cx);
        window.render_frame(cx);
        let marked = handler.marked_text_range(window, cx).expect("marked range");
        assert_eq!(marked, 2..4);
        handler
            .bounds_for_range(marked, window, cx)
            .expect("candidate bounds")
    });
    assert!(editor_bounds.contains(&rect.origin));
    assert!(editor_bounds.contains(&rect.center()));
    assert!(rect.size.width > px(0.));
    assert!(rect.size.height > px(0.));
}

#[gpui_kit::test]
fn empty_editor_is_empty_until_marked_text_appears(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "");
    draw(test_cx);
    assert!(host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).is_empty_including_composition()
    }));
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "n", Some(1..1), cx);
    });
    assert!(!host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).is_empty_including_composition()
    }));
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "", None, cx);
    });
    assert!(host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).is_empty_including_composition()
    }));
}

#[gpui_kit::test]
fn caret_follows_marked_text_and_returns_to_the_selection(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "阿斯顿\n");
    draw(test_cx);
    click_end(test_cx, "阿斯顿");
    draw(test_cx);
    let committed = caret_bounds(test_cx, &host);
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "a s da s d", None, cx);
    });
    let composing = caret_bounds(test_cx, &host);
    assert!(
        composing.left() > committed.left(),
        "the caret follows the marked text: {composing:?} vs {committed:?}"
    );
    let selected =
        with_input(test_cx, &host, |input, cx| input.selected_text_range(cx)).expect("selection");
    assert_eq!(selected.range, 13..13);
    let marked_end = range_bounds(test_cx, &host, selected.range.end..selected.range.end);
    assert_eq!(marked_end.left(), composing.left());
    assert_eq!(marked_end.top(), composing.top());
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "", None, cx);
    });
    let cancelled = caret_bounds(test_cx, &host);
    assert_eq!(cancelled.left(), committed.left());
    assert_eq!(cancelled.top(), committed.top());
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "a s da s d", None, cx);
        input.unmark_text(cx);
    });
    let unmarked = caret_bounds(test_cx, &host);
    assert_eq!(unmarked.left(), composing.left());
    assert_eq!(unmarked.top(), composing.top());
}

#[gpui_kit::test]
fn caret_follows_the_selected_range_inside_marked_text(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    click_end(test_cx, "ab");
    draw(test_cx);
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, "asd", Some(1..2), cx);
    });
    let composing = caret_bounds(test_cx, &host);
    let selected =
        with_input(test_cx, &host, |input, cx| input.selected_text_range(cx)).expect("selection");
    assert_eq!(selected.range, 3..4);
    let selected_end = range_bounds(test_cx, &host, 4..4);
    assert_eq!(selected_end.left(), composing.left());
    assert_eq!(selected_end.top(), composing.top());
    let marked_end = range_bounds(test_cx, &host, 5..5);
    assert!(
        composing.left() < marked_end.left(),
        "the caret sits inside the marked text: {composing:?} vs {marked_end:?}"
    );
    with_input(test_cx, &host, |input, cx| {
        input.commit_text("中", cx);
    });
    let committed = caret_bounds(test_cx, &host);
    let end = range_bounds(test_cx, &host, 3..3);
    assert_eq!(committed.left(), end.left());
    assert_eq!(committed.top(), end.top());
    assert!(committed.left() > range_bounds(test_cx, &host, 2..2).left());
}

#[gpui_kit::test]
fn marked_text_wraps_in_a_later_block_and_keeps_the_caret_on_its_line(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "第一段\n\n第二段\n");
    draw(test_cx);
    click_end(test_cx, "第二段");
    draw(test_cx);
    let committed = caret_bounds(test_cx, &host);
    let marked = "a".repeat(300);
    with_input(test_cx, &host, |input, cx| {
        input.compose_text(None, &marked, None, cx);
    });
    let composing = caret_bounds(test_cx, &host);
    assert!(
        composing.top() > committed.top(),
        "the marked text wraps below the committed line: {composing:?} vs {committed:?}"
    );
    let selected =
        with_input(test_cx, &host, |input, cx| input.selected_text_range(cx)).expect("selection");
    let marked_end = range_bounds(test_cx, &host, selected.range.end..selected.range.end);
    assert_eq!(marked_end.left(), composing.left());
    assert_eq!(marked_end.top(), composing.top());
}

#[gpui_kit::test]
fn text_input_is_refused_in_read_only_mode(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "Hello\n");
    host.update(test_cx, |host, cx| {
        host.editor.update(cx, |editor, cx| {
            editor.set_read_only(true, cx);
        })
    });
    draw(test_cx);
    click_end(test_cx, "Hello");
    let accepts = with_handler(test_cx, &host, |handler, window, cx| {
        handler.accepts_text_input(window, cx)
    });
    assert!(!accepts);
    test_cx.update(|window, cx| window.input("a", cx));
    test_cx.simulate_keystrokes("backspace");
    assert_eq!(edited_source(test_cx, &host), None);
}

#[gpui_kit::test]
fn newline_commit_splits_block(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    let (events, _subscription) = subscribe(test_cx, &host);
    click_start(test_cx, "ab");
    test_cx.simulate_keystrokes("right");
    with_input(test_cx, &host, |input, cx| input.commit_text("\n", cx));
    assert_eq!(&*events.borrow(), &[EditorEvent::Changed]);
    assert_eq!(edited_source(test_cx, &host), Some("a\n\nb\n".to_string()));
}

#[gpui_kit::test]
fn plain_typing_inserts_text_and_coalesces_undo(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "ab\n");
    draw(test_cx);
    click_end(test_cx, "ab");
    test_cx.update(|window, cx| window.input("abc", cx));
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..5, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("ababc"));
    test_cx.simulate_keystrokes(&command("z"));
    assert_eq!(edited_source(test_cx, &host), None);
    let text = with_handler(test_cx, &host, |handler, window, cx| {
        let mut adjusted = None;
        handler.text_for_range(0..2, &mut adjusted, window, cx)
    });
    assert_eq!(text.as_deref(), Some("ab"));
}
