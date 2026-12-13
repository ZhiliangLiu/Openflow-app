use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use app::{
    AppHandle, CreativeDefaults, NewSemanticProject, WorkspacePath, test_support::TestAppHarness,
};
use gpui_kit::base::test_support::snapshots;
use gpui_kit::base::v_flex;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Context, ElementInputHandler, Entity, Focusable as _,
    InputHandler as _, IntoElement, Modifiers, ParentElement as _, Pixels, Render, ScrollDelta,
    ScrollEvent, Styled as _, Subscription, TestAppContext, VisualTestContext, Window, point, px,
    size,
};
use rich_text::{EditorEvent, RichTextEditor};
use theme::{ThemePreference, ThemeRegistry};

use ui::agent::composer::{Composer, ComposerEvent};
use ui::design::{
    ReferenceAnchor, ReferenceDetails, ReferenceDetailsEvent, ReferenceEditField,
    apply_reference_edit, reference_addresses, reference_catalog_for,
};
use ui::state::AppState;

const LINXIAO: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
    <media id="front" src="media/imports/young.png" name="正面照" />
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
    <media id="rain" src="media/imports/elder.png" name="雨中" />
  </variant>
  <variant id="child" name="孩童">
    <desc>尚未长开。</desc>
  </variant>
</entity>
"#;

fn install_test_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    });
    ui::i18n::apply_locale(ui::i18n::LocalePreference::En, None);
}

fn start_runtime() -> tokio::runtime::Runtime {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    ui::state::runtime::install(runtime.handle().clone());
    runtime
}

fn create_project(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    directory: &Path,
) -> PathBuf {
    let request = NewSemanticProject::new(directory.to_path_buf(), "Reference edit")
        .with_creative_defaults(
            CreativeDefaults::new("16:9", "1080p", 24, "zh-CN").expect("creative defaults"),
        );
    runtime
        .block_on(handle.create_semantic_project(request))
        .expect("project created");
    directory.to_path_buf()
}

fn write_file(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, body: &str) {
    let path = WorkspacePath::parse(path).expect("workspace path");
    runtime
        .block_on(handle.write_project_file(&path, body, None))
        .expect("file written");
}

fn prepare_project(
    cx: &mut TestAppContext,
    runtime: &tokio::runtime::Runtime,
    harness: &TestAppHarness,
) -> (Entity<AppState>, tempfile::TempDir) {
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, runtime, directory.path());
    write_file(&handle, runtime, "entities/linxiao.xml", LINXIAO);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    install_test_theme(cx);
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    (state, directory)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn chip_bounds(cx: &mut VisualTestContext, label: &str) -> gpui_kit::Bounds<Pixels> {
    cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .find(|snapshot| snapshot.label() == Some(label))
            .map(|snapshot| snapshot.bounds())
            .expect("rendered chip")
    })
}

fn rightmost_chip_bounds(cx: &mut VisualTestContext, label: &str) -> gpui_kit::Bounds<Pixels> {
    cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .filter(|snapshot| snapshot.label() == Some(label))
            .map(|snapshot| snapshot.bounds())
            .fold(
                None,
                |rightmost: Option<gpui_kit::Bounds<Pixels>>, bounds| match rightmost {
                    Some(current) if current.left() >= bounds.left() => Some(current),
                    Some(_) | None => Some(bounds),
                },
            )
            .expect("rendered chip")
    })
}

fn details_bounds(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(|window, _| window.find("reference-details-surface").bounds())
}

fn assert_overlay_sits_below_chip(
    cx: &mut VisualTestContext,
    chip: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let overlay = details_bounds(cx);
    assert!(
        (overlay.left() - chip.left()).abs() <= px(1.),
        "{overlay:?} should share the chip's left edge {chip:?}"
    );
    assert!(
        overlay.top() >= chip.bottom() - px(1.),
        "{overlay:?} should sit below the chip {chip:?}"
    );
    overlay
}

fn editor_source(cx: &mut VisualTestContext, editor: &Entity<RichTextEditor>) -> String {
    editor.read_with(cx, |editor, _| editor.source_text().to_owned())
}

struct ReferenceEditorHost {
    app_state: Entity<AppState>,
    editor: Entity<RichTextEditor>,
    details: Entity<ReferenceDetails>,
    _subscriptions: Vec<Subscription>,
}

impl ReferenceEditorHost {
    fn refresh_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let sources = reference_addresses(self.editor.read(cx).source_text());
        let catalog = reference_catalog_for(snapshot.core(), &sources);
        self.editor
            .update(cx, |editor, cx| editor.set_references(catalog, cx));
    }

    fn open_details(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).is_composing() {
            return;
        }
        let Some(anchor) = self
            .editor
            .update(cx, |editor, cx| editor.track_reference(&source, cx))
        else {
            return;
        };
        self.details.update(cx, |details, cx| {
            details.open(source, ReferenceAnchor::tracking(anchor), window, cx);
        });
    }

    fn edit_reference(
        &mut self,
        source: String,
        replacement: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match apply_reference_edit(&self.editor, &source, &replacement, window, cx) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                logging::warn!(reason = ?error, "test reference edit refused");
                return;
            }
        }
        self.refresh_catalog(cx);
        let anchor = self
            .editor
            .update(cx, |editor, cx| editor.track_reference(&replacement, cx));
        self.details.update(cx, |details, cx| {
            details.retarget(replacement, anchor.map(ReferenceAnchor::tracking), cx);
        });
    }

    fn restore_focus(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.focus_reference(&source, window, cx);
        });
    }

    fn clear_tracked_reference(&mut self, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.clear_tracked_reference(cx));
    }

    fn restore_focus_without_reveal(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |editor, cx| {
            if !editor.focus_reference_without_reveal(&source, window, cx) {
                editor.focus(window, cx);
            }
        });
    }
}

impl Render for ReferenceEditorHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(self.editor.clone())
            .child(self.details.clone())
    }
}

fn editor_host(
    state: Entity<AppState>,
    cx: &mut TestAppContext,
) -> (Entity<ReferenceEditorHost>, &mut VisualTestContext) {
    editor_host_with_source(state, "甲 @{linxiao} 乙\n".to_string(), cx)
}

fn editor_host_with_source(
    state: Entity<AppState>,
    source: String,
    cx: &mut TestAppContext,
) -> (Entity<ReferenceEditorHost>, &mut VisualTestContext) {
    cx.add_window_view(move |window, cx| {
        let editor = RichTextEditor::open(&source, window, cx).expect("editor opens");
        let details = cx.new(|cx| ReferenceDetails::new(state.clone(), cx));
        let editor_subscription = cx.subscribe_in(
            &editor,
            window,
            |host: &mut ReferenceEditorHost, _, event: &EditorEvent, window, cx| match event {
                EditorEvent::ReferenceActivated(source) => {
                    host.open_details(source.clone(), window, cx);
                }
                EditorEvent::ReferenceJumpRequested(_) => {}
                EditorEvent::Changed
                | EditorEvent::LinkActivated(_)
                | EditorEvent::ImageRequested(_)
                | EditorEvent::PasteRequested { .. } => {}
                _ => {}
            },
        );
        let details_subscription = cx.subscribe_in(
            &details,
            window,
            |host: &mut ReferenceEditorHost, _, event: &ReferenceDetailsEvent, window, cx| {
                match event {
                    ReferenceDetailsEvent::Edit {
                        source,
                        replacement,
                    } => {
                        host.edit_reference(source.clone(), replacement.clone(), window, cx);
                    }
                    ReferenceDetailsEvent::Jump { .. } => {}
                    ReferenceDetailsEvent::Dismissed {
                        source,
                        restore_focus: true,
                    } => {
                        host.restore_focus(source.clone(), window, cx);
                        host.clear_tracked_reference(cx);
                    }
                    ReferenceDetailsEvent::Dismissed {
                        restore_focus: false,
                        ..
                    } => {
                        host.clear_tracked_reference(cx);
                    }
                    ReferenceDetailsEvent::AnchorLost { source } => {
                        host.restore_focus_without_reveal(source.clone(), window, cx);
                        host.clear_tracked_reference(cx);
                    }
                    _ => {}
                }
            },
        );
        let mut host = ReferenceEditorHost {
            app_state: state,
            editor,
            details,
            _subscriptions: vec![editor_subscription, details_subscription],
        };
        host.refresh_catalog(cx);
        host
    })
}

#[gpui_kit::test]
fn editing_variant_media_and_selector_rewrites_the_reference_and_escape_restores_focus(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (host, window) = editor_host(state, cx);
    let editor = host.read_with(window, |host, _| host.editor.clone());
    draw(window);
    let bounds = chip_bounds(window, "Entity 林霄");
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
    assert!(host.read_with(window, |host, cx| host.details.read(cx).state().is_some()));
    window.update(|window, cx| {
        window.click("reference-details-panel-choice-variant-linxiao/elder", cx);
    });
    window.run_until_parked();
    assert_eq!(editor_source(window, &editor), "甲 @{linxiao/elder} 乙\n");
    draw(window);
    window.update(|window, cx| {
        window.click(
            "reference-details-panel-choice-media-linxiao/elder/rain",
            cx,
        );
    });
    window.run_until_parked();
    assert_eq!(
        editor_source(window, &editor),
        "甲 @{linxiao/elder/rain} 乙\n"
    );
    draw(window);
    window.update(|window, cx| {
        window.click(
            "reference-details-panel-choice-selector-linxiao/elder/rain#image",
            cx,
        );
    });
    window.run_until_parked();
    assert_eq!(
        editor_source(window, &editor),
        "甲 @{linxiao/elder/rain#image} 乙\n"
    );
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    window.update(|window, cx| {
        assert!(editor.read(cx).focus_handle(cx).is_focused(window));
        assert_eq!(
            editor.read(cx).selected_source_text(),
            "@{linxiao/elder/rain#image}"
        );
    });
    window.simulate_keystrokes(&format!(
        "{}-z",
        if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        }
    ));
    assert_eq!(
        editor_source(window, &editor),
        "甲 @{linxiao/elder/rain} 乙\n"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

struct ComposerHost {
    composer: Entity<Composer>,
}

impl Render for ComposerHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.composer.clone()
    }
}

fn composer_host(
    state: Entity<AppState>,
    cx: &mut TestAppContext,
) -> (Entity<ComposerHost>, &mut VisualTestContext) {
    cx.add_window_view(move |window, cx| {
        let composer = cx.new(|cx| Composer::new(window, cx));
        let snapshot = state.read(cx).semantic_snapshot().cloned();
        composer.update(cx, |composer, cx| {
            composer.set_semantic_snapshot(snapshot, cx);
        });
        ComposerHost { composer }
    })
}

#[gpui_kit::test]
fn a_reference_edit_during_ime_composition_is_ignored(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (host, window) = composer_host(state, cx);
    let composer = host.read_with(window, |host, _| host.composer.clone());
    window.update(|window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_value("@{linxiao}", window, cx);
            composer.focus(window, cx);
        });
        window.draw(cx).clear(cx);
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let _subscription = window.update(|_, cx| {
        cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
    });
    let input = composer
        .read_with(window, |composer, _| composer.input().cloned())
        .expect("composer input");
    window.update(|window, cx| {
        let bounds = window.find("rich-text-editor").bounds();
        let mut handler = ElementInputHandler::new(bounds, input.clone());
        handler.replace_and_mark_text_in_range(Some(0..0), "n", Some(1..1), window, cx);
    });
    window.update(|window, cx| {
        assert!(input.read(cx).is_composing());
        let outcome = apply_reference_edit(&input, "@{linxiao}", "@{linxiao/elder}", window, cx);
        assert!(matches!(outcome, Ok(false)));
    });
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    window.update(|window, cx| {
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
        assert!(
            !events.borrow().iter().any(|event| matches!(
                event,
                ComposerEvent::ReferenceActivated(_) | ComposerEvent::Send { .. }
            )),
            "{:?}",
            events.borrow()
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn editing_the_second_identical_reference_keeps_the_picker_and_edit_on_it(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (host, window) =
        editor_host_with_source(state, "甲 @{linxiao} 乙 @{linxiao} 丙\n".to_string(), cx);
    let editor = host.read_with(window, |host, _| host.editor.clone());
    draw(window);
    let bounds = rightmost_chip_bounds(window, "Entity 林霄");
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
    assert!(host.read_with(window, |host, cx| host.details.read(cx).state().is_some()));
    assert_overlay_sits_below_chip(window, bounds);
    window.update(|window, cx| {
        window.click("reference-details-panel-choice-variant-linxiao/elder", cx);
    });
    window.run_until_parked();
    assert_eq!(
        editor_source(window, &editor),
        "甲 @{linxiao} 乙 @{linxiao/elder} 丙\n"
    );
    draw(window);
    let retargeted = chip_bounds(window, "Variant 林霄 · 老年");
    let first = chip_bounds(window, "Entity 林霄");
    assert!(
        retargeted.left() > first.left(),
        "{retargeted:?} should be the edited second occurrence, not {first:?}"
    );
    assert_overlay_sits_below_chip(window, retargeted);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn scrolling_under_the_open_picker_keeps_it_on_the_chip_and_closes_when_it_leaves_view(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let mut source = String::new();
    for index in 0..6 {
        source.push_str(&format!("开头{index}。\n\n"));
    }
    source.push_str("甲 @{linxiao} 乙\n\n");
    for index in 0..80 {
        source.push_str(&format!("第{index}段。\n\n"));
    }
    let (host, window) = editor_host_with_source(state, source, cx);
    draw(window);
    let bounds = chip_bounds(window, "Entity 林霄");
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
    let before = assert_overlay_sits_below_chip(window, bounds);
    window.simulate_mouse_move(point(px(760.), px(560.)), None, Modifiers::default());
    draw(window);
    window.simulate_event(ScrollEvent {
        position: point(px(760.), px(560.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    draw(window);
    let scrolled = chip_bounds(window, "Entity 林霄");
    let after = details_bounds(window);
    assert!(
        after.top() < before.top(),
        "{after:?} should follow the scrolled chip from {before:?} in the same frame"
    );
    assert_overlay_sits_below_chip(window, scrolled);
    window.simulate_event(ScrollEvent {
        position: point(px(760.), px(560.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-4000.))),
        ..Default::default()
    });
    draw(window);
    window.update(|window, cx| {
        assert!(host.read(cx).details.read(cx).state().is_none());
        assert!(
            host.read(cx)
                .editor
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        assert_eq!(
            host.read(cx).editor.read(cx).selected_source_text(),
            "@{linxiao}"
        );
        assert!(
            snapshots(window)
                .into_iter()
                .filter(|snapshot| snapshot.label() == Some("Entity 林霄"))
                .all(|snapshot| !snapshot.visible()),
            "closing the picker must not scroll the chip back into view"
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn resizing_under_the_open_picker_keeps_it_inside_the_window(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (host, window) = editor_host(state, cx);
    draw(window);
    let bounds = chip_bounds(window, "Entity 林霄");
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
    assert_overlay_sits_below_chip(window, bounds);
    window.simulate_resize(size(px(360.), px(700.)));
    window.update(|window, cx| window.render_frame(cx));
    window.run_until_parked();
    let chip = chip_bounds(window, "Entity 林霄");
    let overlay = details_bounds(window);
    assert!(host.read_with(window, |host, cx| host.details.read(cx).state().is_some()));
    assert!(
        overlay.left() >= px(8.) - px(0.5) && overlay.right() <= px(360.) - px(8.) + px(0.5),
        "{overlay:?} should stay inside the resized window"
    );
    assert!(
        overlay.top() >= chip.bottom() - px(1.),
        "{overlay:?} should stay below the resized chip {chip:?}"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn a_picker_without_room_below_flips_above_the_chip(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let mut source = String::new();
    for index in 0..10 {
        source.push_str(&format!("开头{index}。\n\n"));
    }
    source.push_str("甲 @{linxiao} 乙\n\n");
    for index in 0..10 {
        source.push_str(&format!("结尾{index}。\n\n"));
    }
    let (host, window) = editor_host_with_source(state, source, cx);
    draw(window);
    let bounds = chip_bounds(window, "Entity 林霄");
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
    window.simulate_resize(size(px(800.), px(500.)));
    window.update(|window, cx| window.render_frame(cx));
    window.run_until_parked();
    let overlay = details_bounds(window);
    let chip = chip_bounds(window, "Entity 林霄");
    assert!(host.read_with(window, |host, cx| host.details.read(cx).state().is_some()));
    assert!(
        overlay.bottom() <= chip.top() + px(1.),
        "{overlay:?} should flip above the chip {chip:?}"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn removing_the_reference_closes_the_picker_and_returns_focus(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (host, window) = editor_host(state, cx);
    draw(window);
    let bounds = chip_bounds(window, "Entity 林霄");
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
    assert!(host.read_with(window, |host, cx| host.details.read(cx).state().is_some()));
    window.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.editor.update(cx, |editor, cx| {
                editor
                    .set_source_text("没有引用了\n", window, cx)
                    .expect("source replaced");
            });
        });
    });
    window.run_until_parked();
    draw(window);
    window.update(|window, cx| {
        assert!(host.read(cx).details.read(cx).state().is_none());
        assert!(
            host.read(cx)
                .editor
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn clicking_outside_closes_without_changing_the_reference(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (host, window) = editor_host(state, cx);
    let editor = host.read_with(window, |host, _| host.editor.clone());
    draw(window);
    let bounds = chip_bounds(window, "Entity 林霄");
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
    assert!(host.read_with(window, |host, cx| host.details.read(cx).state().is_some()));
    window.simulate_click(point(px(720.), px(620.)), Modifiers::default());
    window.run_until_parked();
    assert!(host.read_with(window, |host, cx| host.details.read(cx).state().is_none()));
    assert_eq!(editor_source(window, &editor), "甲 @{linxiao} 乙\n");
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn keyboard_navigation_edits_variant_media_and_selector(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (host, window) = editor_host(state, cx);
    let editor = host.read_with(window, |host, _| host.editor.clone());
    draw(window);
    let bounds = chip_bounds(window, "Entity 林霄");
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
    window.simulate_keystrokes("tab");
    window.simulate_keystrokes("right");
    window.simulate_keystrokes("right");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(editor_source(window, &editor), "甲 @{linxiao/elder} 乙\n");
    window.simulate_keystrokes("tab");
    window.simulate_keystrokes("right");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(
        editor_source(window, &editor),
        "甲 @{linxiao/elder/rain} 乙\n"
    );
    window.simulate_keystrokes("tab");
    window.simulate_keystrokes("right");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(
        editor_source(window, &editor),
        "甲 @{linxiao/elder/rain#name} 乙\n"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn invalid_variant_media_and_selector_combinations_are_not_offered(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (details, window) = cx.add_window_view(|_, cx| ReferenceDetails::new(state, cx));
    window.update(|window, cx| {
        details.update(cx, |details, cx| {
            details.open("@{linxiao/child}", point(px(24.), px(24.)), window, cx);
        });
    });
    let options = details.read_with(window, |details, cx| details.edit_options(cx));
    let options = options.expect("edit options");
    assert_eq!(options.choices(ReferenceEditField::Variant).len(), 3);
    assert!(options.choices(ReferenceEditField::Media).is_empty());
    assert!(
        options
            .choices(ReferenceEditField::Selector)
            .iter()
            .all(|choice| choice.label() != "Image"),
        "{:?}",
        options
            .choices(ReferenceEditField::Selector)
            .iter()
            .map(|choice| choice.label().to_owned())
            .collect::<Vec<_>>()
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn a_composer_enter_on_a_selected_reference_requests_the_picker(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (host, window) = composer_host(state, cx);
    let composer = host.read_with(window, |host, _| host.composer.clone());
    window.update(|window, cx| {
        composer.update(cx, |composer, cx| {
            composer.set_value("@{linxiao}", window, cx);
            composer.focus(window, cx);
        });
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let _subscription = window.update(|_, cx| {
        cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let input = composer
        .read_with(window, |composer, _| composer.input().cloned())
        .expect("composer input");
    window.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.focus_reference("@{linxiao}", window, cx);
        });
    });
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| matches!(event, ComposerEvent::ReferenceActivated(source) if source == "@{linxiao}")),
        "{:?}",
        events.borrow()
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
