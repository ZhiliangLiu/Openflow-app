use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use app::test_support::TestAppHarness;
use app::{
    AppHandle, CanvasNode, CanvasNodeData, CreativeDefaults, NewSemanticProject, NodeId, Point,
    ReferenceView, SemanticCanvasEdit, ViewPatch, WorkspacePath,
};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, point, px, size};
use theme::{AppTheme, ThemePreference, ThemeRegistry};

use ui::design::{ReferenceDetails, ReferenceDetailsEvent, ReferenceEditField};
use ui::state::{AppState, UiPreferences};
use ui::workspace::semantic_library::LibraryFilter;
use ui::workspace::workspace::WorkspaceShell;
use ui::workspace::{WorkspaceRightTab, WorkspaceTabTarget};

const LINXIAO: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
"#;

const SHOT: &str = r#"<image-gen id="shot01" name="镜头一">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao} 推开木门。</prompt>
</image-gen>
"#;

const SCRIPT: &str = r#"---
id: script
kind: script
name: 雨夜
summary: 第一集
---

## 客栈初遇 {#s01}

@{linxiao} 推开木门，@{linxiao/elder} 在灯下抬头。@{missing} 不存在。

## 转身 {#s02}

@{shot01} 定格。
"#;

fn install_test_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    });
}

fn start_runtime() -> tokio::runtime::Runtime {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    ui::state::runtime::install(runtime.handle().clone());
    runtime
}

fn pump(runtime: &tokio::runtime::Runtime) {
    runtime.block_on(async {
        tokio::time::sleep(Duration::from_millis(10)).await;
    });
}

fn create_project(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    directory: &Path,
) -> PathBuf {
    let request = NewSemanticProject::new(directory.to_path_buf(), "Reference jump")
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

fn refresh(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
}

fn app_state(handle: &AppHandle, cx: &mut TestAppContext) -> Entity<AppState> {
    cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)))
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
    write_file(&handle, runtime, "canvases/main/nodes/shot01.xml", SHOT);
    write_file(&handle, runtime, "docs/script.md", SCRIPT);
    refresh(&handle, runtime);
    install_test_theme(cx);
    (app_state(&handle, cx), directory)
}

fn workspace_window<'a>(
    state: Entity<AppState>,
    handle: &AppHandle,
    cx: &'a mut TestAppContext,
) -> (Entity<WorkspaceShell>, &'a mut gpui_kit::VisualTestContext) {
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    (shell, window)
}

fn wait_until(
    runtime: &tokio::runtime::Runtime,
    window: &mut gpui_kit::VisualTestContext,
    mut ready: impl FnMut(&mut gpui_kit::VisualTestContext) -> bool,
) {
    for _ in 0..600 {
        window.run_until_parked();
        if ready(window) {
            return;
        }
        pump(runtime);
    }
    panic!("condition never became true");
}

#[gpui_kit::test]
fn jumping_to_an_entity_reference_opens_the_inspector_and_reveals_the_library(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (shell, window) = workspace_window(state, &handle, cx);
    window.update(|window, cx| {
        let library = shell.read(cx).library().clone();
        library.update(cx, |library, cx| {
            library.set_filter(LibraryFilter::Documents, cx);
            library.set_query("客栈", window, cx);
        });
    });
    window.update(|window, cx| {
        let outcome = shell.update(cx, |shell, cx| {
            shell.jump_to_reference("@{linxiao/elder}", window, cx)
        });
        assert!(outcome.is_ok(), "{outcome:?}");
        assert_eq!(shell.read(cx).right_tab(), WorkspaceRightTab::Inspector);
        assert_eq!(
            shell.read(cx).inspector_selection(cx).as_deref(),
            Some("linxiao/elder")
        );
        assert_eq!(
            shell.read(cx).inspector_variant(cx).as_deref(),
            Some("elder")
        );
        assert_eq!(
            shell
                .read(cx)
                .library()
                .read(cx)
                .selected_address()
                .map(str::to_owned)
                .as_deref(),
            Some("linxiao")
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn jumping_to_a_document_reference_opens_the_tab(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (shell, window) = workspace_window(state, &handle, cx);
    window.update(|window, cx| {
        let outcome = shell.update(cx, |shell, cx| {
            shell.jump_to_reference("@{script/s02}", window, cx)
        });
        assert!(outcome.is_ok(), "{outcome:?}");
    });
    wait_until(&runtime, window, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .document_panel()
                .is_some_and(|panel| panel.read(cx).is_loaded())
        })
    });
    let expected = WorkspaceTabTarget::Document(
        WorkspacePath::parse("docs/script.md").expect("document path"),
    );
    window.update(|_, cx| {
        assert_eq!(shell.read(cx).tabs().active_target(), Some(&expected));
        let panel = shell
            .read(cx)
            .document_panel()
            .cloned()
            .expect("document panel");
        let caret = panel.read(cx).caret_source(cx).expect("revealed caret");
        assert_eq!(caret.text(), "转身 {#s02}");
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn jumping_to_a_generation_node_centers_the_open_canvas(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&canvas_path))
        .expect("canvas view");
    let edit = SemanticCanvasEdit::new(canvas_path.clone())
        .expected_revision(view.revision().clone())
        .with_patches(vec![ViewPatch::AddNode {
            index: 0,
            node: CanvasNode::new(
                NodeId::parse("mounted-shot").expect("node id"),
                CanvasNodeData::Reference(
                    ReferenceView::new("shot01".to_owned()).expect("reference view"),
                ),
                Point::new(120.0, 80.0).expect("point"),
            ),
        }]);
    runtime
        .block_on(handle.apply_semantic_canvas_edit(edit, Default::default()))
        .expect("canvas mounts");
    let (shell, window) = workspace_window(state, &handle, cx);
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_target(
                WorkspaceTabTarget::Canvas(canvas_path.clone()),
                window,
                cx,
            );
        });
    });
    wait_until(&runtime, window, |window| {
        window.update(|_, cx| {
            shell.read(cx).semantic_canvas_panel().is_some_and(|panel| {
                panel
                    .read(cx)
                    .projection()
                    .cards()
                    .iter()
                    .any(|card| card.address() == Some("shot01"))
            })
        })
    });
    let (panel, motion) = window.update(|window, cx| {
        window.activate_window();
        cx.set_reduce_motion(false);
        let outcome = shell.update(cx, |shell, cx| {
            shell.jump_to_reference("@{shot01}", window, cx)
        });
        assert!(outcome.is_ok(), "{outcome:?}");
        let panel = shell
            .read(cx)
            .semantic_canvas_panel()
            .cloned()
            .expect("semantic canvas panel");
        assert_eq!(
            panel.read(cx).selected_node_ids(),
            vec![NodeId::parse("mounted-shot").expect("node id")]
        );
        (panel, cx.global::<AppTheme>().style.motion)
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx);
    });
    window.background_executor.advance_clock(motion.normal);
    let target = window.update(|window, cx| {
        window.simulate_next_frame(cx);
        panel.read(cx).viewport()
    });
    assert_ne!(target.offset, node_graph::Point::default());
    window.run_until_parked();
    window.background_executor.advance_clock(motion.slow);
    wait_until(&runtime, window, |_| {
        handle.local_project_state().is_ok_and(|state| {
            state.viewport(canvas_path.as_str()).is_some_and(|saved| {
                saved.x() == f64::from(target.offset.x)
                    && saved.y() == f64::from(target.offset.y)
                    && saved.zoom() == f64::from(target.zoom)
            })
        })
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn a_broken_reference_shows_the_existing_diagnostic_in_the_details(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (details, window) = cx.add_window_view(|_, cx| ReferenceDetails::new(state, cx));
    window.update(|window, cx| {
        details.update(cx, |details, cx| {
            details.open("@{missing}", point(px(24.), px(24.)), window, cx);
        });
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("reference-details-diagnostic").is_some());
        assert!(window.try_find("reference-details-jump").is_none());
        assert!(details.read(cx).state().is_some());
    });
    window.simulate_keystrokes("enter");
    window.update(|_, cx| {
        assert!(details.read(cx).state().is_some());
    });
    window.simulate_keystrokes("escape");
    window.update(|_, cx| {
        assert!(details.read(cx).state().is_none());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn reference_details_show_the_selector_label_and_the_raw_address(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    let (details, window) = cx.add_window_view(|_, cx| ReferenceDetails::new(state, cx));
    window.update(|window, cx| {
        details.update(cx, |details, cx| {
            details.open("@{linxiao#name}", point(px(24.), px(24.)), window, cx);
        });
    });
    window.update(|_, cx| {
        let content = details.read(cx).content(cx).expect("reference content");
        assert_eq!(content.name(), "林霄 · Name");
        assert_eq!(content.address(), "@{linxiao#name}");
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn enter_in_the_details_requests_the_jump_and_escape_restores_focus(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (details, window) = cx.add_window_view(|_, cx| ReferenceDetails::new(state, cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let _subscription = window.update(|_, cx| {
        cx.subscribe(&details, move |_, event: &ReferenceDetailsEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
    });
    window.update(|window, cx| {
        details.update(cx, |details, cx| {
            details.open("@{linxiao}", point(px(24.), px(24.)), window, cx);
        });
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    window.simulate_keystrokes("enter");
    window.update(|_, cx| {
        assert!(details.read(cx).state().is_none());
    });
    assert!(
        events.borrow().iter().any(|event| matches!(
            event,
            ReferenceDetailsEvent::Jump { source } if source == "@{linxiao}"
        )),
        "{:?}",
        events.borrow()
    );
    window.update(|window, cx| {
        details.update(cx, |details, cx| {
            details.open("@{linxiao}", point(px(24.), px(24.)), window, cx);
        });
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    window.simulate_keystrokes("tab");
    window.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    });
    window.run_until_parked();
    window.update(|_, cx| {
        assert!(details.read(cx).state().is_none());
    });
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| matches!(event, ReferenceDetailsEvent::Jump { .. })),
        "{:?}",
        events.borrow()
    );
    window.update(|window, cx| {
        details.update(cx, |details, cx| {
            details.open("@{linxiao}", point(px(24.), px(24.)), window, cx);
        });
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    window.simulate_keystrokes("escape");
    window.update(|_, cx| {
        assert!(details.read(cx).state().is_none());
    });
    assert!(
        events.borrow().iter().any(|event| matches!(
            event,
            ReferenceDetailsEvent::Dismissed {
                source,
                restore_focus: true,
            } if source == "@{linxiao}"
        )),
        "{:?}",
        events.borrow()
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn a_broken_reference_does_not_navigate(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let (shell, window) = workspace_window(state, &handle, cx);
    window.update(|window, cx| {
        let before = shell.read(cx).tabs().active_target().cloned();
        let outcome = shell.update(cx, |shell, cx| {
            shell.jump_to_reference("@{missing}", window, cx)
        });
        assert!(outcome.is_err(), "{outcome:?}");
        assert_eq!(shell.read(cx).tabs().active_target().cloned(), before);
        assert_eq!(shell.read(cx).right_tab(), WorkspaceRightTab::Assistant);
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn document_editor_mention_completion_excludes_canvas_nodes(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    write_file(
        &handle,
        &runtime,
        "docs/picker.md",
        "---\nid: picker\nkind: script\nname: Picker\n---\n\n\n\n\n\n\n",
    );
    refresh(&handle, &runtime);
    let (shell, window) = workspace_window(state, &handle, cx);
    let document_path = WorkspacePath::parse("docs/picker.md").expect("document path");
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_target(
                WorkspaceTabTarget::Document(document_path),
                window,
                cx,
            );
        });
    });
    wait_until(&runtime, window, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .document_panel()
                .is_some_and(|panel| panel.read(cx).is_loaded())
        })
    });
    window.update(|window, cx| {
        window.activate_window();
        window.draw(cx).clear(cx);
    });
    let bounds = window.update(|window, _| {
        window.within("doc-body").find("rich-text-editor").bounds()
    });
    window.simulate_click(
        point(bounds.left() + px(40.), bounds.top() + px(32.)),
        gpui_kit::Modifiers::default(),
    );
    window.run_until_parked();
    window.simulate_input("@");
    window.run_until_parked();
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    window.update(|window, _| {
        assert!(
            window.try_find("doc-mention-picker-linxiao").is_some(),
            "global entity missing from document completion"
        );
        assert!(
            window.try_find("doc-mention-picker-shot01").is_none(),
            "canvas node must not appear in document completion"
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn reference_details_edit_options_resolve_canvas_nodes_in_their_scope(
    cx: &mut TestAppContext,
) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let (state, _directory) = prepare_project(cx, &runtime, &harness);
    let scope = app::SymbolScope::Canvas(app::SymbolId::parse("main").expect("canvas"));
    let (details, window) = cx.add_window_view(|_, cx| ReferenceDetails::new(state, cx));
    window.update(|window, cx| {
        details.update(cx, |details, cx| {
            details.set_scope(scope, cx);
            details.open("@{shot01#output}", point(px(24.), px(24.)), window, cx);
        });
    });
    window.update(|_, cx| {
        let options = details.read(cx).edit_options(cx).expect("edit options");
        assert!(
            options
                .choices(ReferenceEditField::Selector)
                .iter()
                .any(|choice| choice.value() == "shot01#output"),
            "{options:?}"
        );
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
