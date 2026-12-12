use std::path::{Path, PathBuf};

use app::test_support::TestAppHarness;
use app::{
    AppHandle, CreativeDefaults, ModelTask, NewSemanticProject, SemanticCanvasCreation, Viewport,
    WorkspacePath,
};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, px, size};
use theme::{ThemePreference, ThemeRegistry};

use ui::home::new_project::{CreationDraft, CreationIssue, CreationPresets};
use ui::home::projects::project_card_summary;
use ui::state::{AppState, UiPreferences};
use ui::workspace::semantic_library::{
    LibraryEntry, LibraryEntryGroup, SemanticLibrary, entries_from_snapshot, search_entries,
};
use ui::workspace::workspace::workspace_key_bindings;
use ui::workspace::{WorkspacePanel, WorkspaceRightTab, WorkspaceShell, WorkspaceTabTarget};

const ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="客栈">
  <alias>The Inn</alias>
  <summary>Inn keeper</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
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
}

fn start_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
}

fn create_project(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    directory: &Path,
) -> PathBuf {
    let request = NewSemanticProject::new(directory.to_path_buf(), "Coverless")
        .with_description(Some("Rainy inn".to_owned()))
        .with_creative_defaults(
            CreativeDefaults::new("16:9", "1080p", 24, "zh-CN").expect("creative defaults"),
        );
    runtime
        .block_on(handle.create_semantic_project(request))
        .expect("project created");
    directory.to_path_buf()
}

fn write_entity(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    let path = WorkspacePath::parse("entities/linxiao.xml").expect("entity path");
    runtime
        .block_on(handle.write_project_file(&path, ENTITY_XML, None))
        .expect("entity written");
}

fn refresh_entity_project(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    write_entity(handle, runtime);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
}

fn app_state(handle: &AppHandle, cx: &mut TestAppContext) -> Entity<AppState> {
    cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)))
}

fn wait_for_entity_text(
    runtime: &tokio::runtime::Runtime,
    handle: &AppHandle,
    window: &mut gpui_kit::VisualTestContext,
    expected: &str,
) -> String {
    let path = WorkspacePath::parse("entities/linxiao.xml").expect("entity path");
    for _ in 0..100 {
        window.run_until_parked();
        let bytes = match runtime.block_on(handle.read_project_file(&path)) {
            Ok(bytes) => bytes,
            Err(error) if error.code().as_str() == "workspace.not_found" => {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
            Err(error) => panic!("entity read: {error:?}"),
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if text.contains(expected) {
            return text;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("entity text never contained {expected}");
}

#[test]
fn project_creation_presets_match_the_design() {
    let locale = CreationPresets::for_locale("zh-CN");
    assert_eq!(locale.aspect_ratio(), "16:9");
    assert_eq!(locale.resolution(), "1080p");
    assert_eq!(locale.fps(), 24);
    assert_eq!(locale.language(), "zh-CN");
    assert_eq!(CreationPresets::for_locale("en-US").language(), "en");
    let defaults = locale.creative_defaults().expect("valid defaults");
    assert_eq!(defaults.aspect_ratio(), "16:9");
    assert_eq!(defaults.resolution(), "1080p");
    assert_eq!(defaults.fps(), 24);
    assert_eq!(defaults.language(), "zh-CN");
}

#[test]
fn creation_form_rejects_missing_names_and_unpaired_models() {
    let presets = CreationPresets::for_locale("en");
    let missing_name = CreationDraft::new("   ", presets.clone()).validate();
    assert_eq!(missing_name, vec![CreationIssue::NameRequired]);
    let unpaired = CreationDraft::new("Inn", presets.clone())
        .with_model_pair(ModelTask::Text, "studio", "  ")
        .validate();
    assert_eq!(unpaired, vec![CreationIssue::ModelPair(ModelTask::Text)]);
    let invalid_language =
        CreationDraft::new("Inn", presets.clone().with_language("not a tag")).validate();
    assert_eq!(invalid_language, vec![CreationIssue::Language]);
    assert!(
        CreationDraft::new("Inn", presets)
            .with_model_pair(ModelTask::Image, "studio", "poster")
            .validate()
            .is_empty()
    );
}

#[test]
fn home_cover_falls_back_to_generated_art() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let summary = runtime
        .block_on(project_card_summary(&handle, directory.path()))
        .expect("project summary");
    assert_eq!(summary.name(), Some("Coverless"));
    assert_eq!(summary.description(), Some("Rainy inn"));
    assert!(summary.cover().is_none());
    assert!(!summary.seed().is_empty());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn library_search_matches_names_aliases_and_initials(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    refresh_entity_project(&handle, &runtime);
    let state = app_state(&handle, cx);
    let snapshot = state
        .read_with(cx, |state, _| state.semantic_snapshot().cloned())
        .expect("semantic snapshot");
    let entries = entries_from_snapshot(&snapshot);
    assert!(entries.iter().any(|entry| entry.address() == "linxiao"));
    let alias_matches = search_entries(&entries, "the inn");
    assert_eq!(
        entries
            .get(*alias_matches.first().expect("alias match"))
            .map(|entry| entry.address()),
        Some("linxiao")
    );
    let initial_matches = search_entries(&entries, "kz");
    assert_eq!(
        entries
            .get(*initial_matches.first().expect("initial match"))
            .map(|entry| entry.address()),
        Some("linxiao")
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn library_rows_move_with_the_keyboard(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    refresh_entity_project(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (library, window) =
        cx.add_window_view(|window, cx| SemanticLibrary::new(state.clone(), window, cx));
    window.update(|_, cx| {
        library.update(cx, |library, cx| {
            library.move_selection(1, cx);
            let selected = library.selected_address().map(str::to_owned);
            assert!(selected.is_some());
            library.activate_selected(cx);
            assert_eq!(library.selected_address(), selected.as_deref());
        });
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn library_tab_width_memory_is_saved_per_project(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let viewport = Viewport::new(10.0, 20.0, 1.5).expect("viewport");
    let (_shell, window) = cx.add_window_view(|window, cx| {
        let mut shell = WorkspaceShell::new(state, prefs, window, cx);
        shell.open_library(window, cx);
        shell.set_panel_width(WorkspacePanel::Library, 312., cx);
        shell.set_canvas_viewport("main", viewport, cx);
        shell
    });
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let mut stored = None;
    for _ in 0..600 {
        window.run_until_parked();
        let state = handle.local_project_state().expect("stored local state");
        if state.panel_width("library") == Some(312)
            && state.viewport("main").map(|viewport| viewport.zoom()) == Some(1.5)
        {
            stored = Some(state);
            break;
        }
        runtime.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        });
    }
    let stored = stored.expect("local state persisted");
    assert_eq!(stored.panel_width("library"), Some(312));
    assert_eq!(stored.panel_tab("left"), Some("library"));
    assert_eq!(
        stored.viewport("main").map(|viewport| viewport.zoom()),
        Some(1.5)
    );

    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (restored, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|_, cx| {
        restored.read_with(cx, |shell, cx| {
            assert_eq!(shell.panel_width(WorkspacePanel::Library, cx), 312.);
        });
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn inspector_at_960_keeps_the_main_area_and_a_320_inspector(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    refresh_entity_project(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|window, cx| {
        window.resize(size(px(960.), px(700.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| {
            shell.open_inspector("linxiao", window, cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        let center = window.find("workspace-center");
        assert!(center.bounds().size.width >= px(420.));
        let right = window.find("workspace-right");
        assert_eq!(right.bounds().size.width, px(320.));
        shell.update(cx, |shell, _cx| {
            assert_eq!(shell.right_tab(), WorkspaceRightTab::Inspector);
            assert!(shell.left_panel_auto_collapsed());
            assert!(window.try_find("workspace-left").is_none());
            assert!(window.try_find("semantic-inspector").is_some());
        });
        shell.update(cx, |shell, cx| shell.toggle_left_panel(cx));
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| {
            assert!(shell.library_overlay_visible());
            assert!(window.try_find("semantic-library-overlay").is_some());
            shell.begin_library_drag(cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, _cx| {
            assert!(!shell.library_overlay_visible());
            assert!(window.try_find("semantic-library-overlay").is_none());
        });
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn workspace_keyboard_bindings_cover_the_panels() {
    let bindings = workspace_key_bindings();
    assert!(bindings.iter().any(|(keys, _, _)| *keys == "secondary-b"));
    assert!(bindings.iter().any(|(keys, _, _)| *keys == "secondary-j"));
    assert!(bindings.iter().any(|(keys, _, _)| *keys == "f2"));
}

#[gpui_kit::test]
fn inspector_name_edit_is_undoable(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    refresh_entity_project(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_inspector("linxiao", window, cx));
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| {
            shell.edit_selected_name("新客栈", window, cx);
        });
    });
    let text = wait_for_entity_text(&runtime, &handle, window, "name=\"新客栈\"");
    assert!(text.contains("<alias>The Inn</alias>"));
    runtime
        .block_on(handle.undo_project())
        .expect("undo request");
    wait_for_entity_text(&runtime, &handle, window, "name=\"客栈\"");
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn library_search_returns_at_most_fifty_matches() {
    let entries = (0..60)
        .map(|index| {
            LibraryEntry::new(
                format!("object{index}"),
                format!("Object {index}"),
                format!("object{index}"),
                LibraryEntryGroup::Entity,
            )
        })
        .collect::<Vec<_>>();
    let matches = search_entries(&entries, "object");
    assert_eq!(matches.len(), 50);
    let fuzzy = search_entries(&entries, "ojc12");
    assert_eq!(fuzzy.len(), 1);
    assert_eq!(
        entries.get(fuzzy[0]).map(|entry| entry.address()),
        Some("object12")
    );
}

#[gpui_kit::test]
fn inspector_alias_edit_is_undoable(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    refresh_entity_project(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_inspector("linxiao", window, cx));
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| {
            shell.add_selected_alias("Innkeeper", window, cx);
        });
    });
    wait_for_entity_text(&runtime, &handle, window, "<alias>Innkeeper</alias>");
    runtime
        .block_on(handle.undo_project())
        .expect("undo request");
    let text = wait_for_entity_text(&runtime, &handle, window, "<alias>The Inn</alias>");
    assert!(!text.contains("<alias>Innkeeper</alias>"));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn opening_a_project_falls_back_when_the_last_canvas_is_invalid(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let broken = WorkspacePath::parse("canvases/broken.json").expect("broken path");
    runtime
        .block_on(handle.write_project_file(&broken, r#"{"openflowCanvas":true,"nodes":[]}"#, None))
        .expect("broken canvas written");
    let mut local = handle.local_project_state().expect("local state");
    local.set_last_canvas(Some(broken.as_str()));
    runtime
        .block_on(handle.save_local_project_state(local))
        .expect("local state saved");
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    let mut restored = None;
    for _ in 0..600 {
        window.run_until_parked();
        if let Some(path) = window.update(|_, cx| {
            shell
                .read(cx)
                .semantic_canvas_panel()
                .map(|panel| panel.read(cx).path().as_str().to_owned())
        }) {
            restored = Some(path);
            break;
        }
        runtime.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        });
    }
    assert_eq!(restored.as_deref(), Some("canvases/main.json"));
    assert_eq!(
        window.update(|_, cx| shell.read(cx).last_canvas().map(str::to_owned)),
        Some("canvases/main.json".to_owned())
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn opening_a_canvas_marks_it_active_for_the_asset_library(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let story = WorkspacePath::parse("canvases/story.json").expect("story path");
    runtime
        .block_on(handle.create_semantic_canvas(
            SemanticCanvasCreation::new(story.clone(), "story", "Story"),
            Default::default(),
        ))
        .expect("story canvas");
    let mut local = handle.local_project_state().expect("local state");
    local.set_last_canvas(Some("canvases/main.json"));
    runtime
        .block_on(handle.save_local_project_state(local))
        .expect("local state saved");
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state.clone(), prefs, window, cx));
    let mut restored = false;
    for _ in 0..600 {
        window.run_until_parked();
        let path = window.update(|_, cx| {
            shell
                .read(cx)
                .semantic_canvas_panel()
                .map(|panel| panel.read(cx).path().as_str().to_owned())
        });
        if path.as_deref() == Some("canvases/main.json") {
            restored = true;
            break;
        }
        runtime.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        });
    }
    assert!(restored, "the remembered main canvas opens first");
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_target(WorkspaceTabTarget::Canvas(story.clone()), true, window, cx);
        });
    });
    let mut opened = false;
    for _ in 0..600 {
        window.run_until_parked();
        let path = window.update(|_, cx| {
            shell
                .read(cx)
                .semantic_canvas_panel()
                .map(|panel| panel.read(cx).path().as_str().to_owned())
        });
        if path.as_deref() == Some("canvases/story.json") {
            opened = true;
            break;
        }
        runtime.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        });
    }
    assert!(opened, "the story canvas opens");
    let active = window.update(|_, cx| state.read(cx).active_canvas());
    assert_eq!(active, Some(story));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn activating_a_canvas_node_opens_the_inspector(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    refresh_entity_project(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let (shell, window) =
        cx.add_window_view(|window, cx| WorkspaceShell::new(state, prefs, window, cx));
    let canvas_path = app::WorkspacePath::parse("canvases/main.json").expect("canvas path");
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| {
            shell.open_target(
                WorkspaceTabTarget::Canvas(canvas_path.clone()),
                true,
                window,
                cx,
            );
        });
    });
    for _ in 0..600 {
        window.run_until_parked();
        if window.update(|_, cx| shell.read(cx).has_semantic_canvas()) {
            break;
        }
        runtime.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        });
    }
    window.update(|window, _cx| window.activate_window());
    window.update(|_, cx| {
        let panel = shell
            .read(cx)
            .semantic_canvas_panel()
            .cloned()
            .expect("semantic canvas panel");
        panel.update(cx, |_, cx| {
            cx.emit(
                ui::canvas::nodes::semantic::SemanticCanvasEvent::OpenInspector(
                    "linxiao".to_owned(),
                ),
            );
        });
    });
    let mut opened = false;
    for _ in 0..600 {
        window.run_until_parked();
        if window.update(|_, cx| {
            shell.read(cx).right_tab() == WorkspaceRightTab::Inspector
                && shell.read(cx).inspector_selection(cx).as_deref() == Some("linxiao")
        }) {
            opened = true;
            break;
        }
        runtime.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        });
    }
    assert!(
        opened,
        "activating a node opens the inspector on its address"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
