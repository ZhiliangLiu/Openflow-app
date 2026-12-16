use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app::test_support::TestAppHarness;
use app::{AppHandle, CreativeDefaults, NewSemanticProject, WorkspacePath};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, px, size};
use theme::{ThemePreference, ThemeRegistry};

use ui::design::EmptyStateVariant;
use ui::state::AppState;
use ui::workspace::semantic_inspector::SemanticInspector;
use ui::workspace::semantic_library::{
    EntityCategory, LIBRARY_SEARCH_ID, LibraryEntryGroup, LibraryFilter, SemanticLibrary,
    SemanticLibraryEvent, entries_from_snapshot, library_card_height, library_empty_state_variant,
    library_filter_id, library_grid_columns, library_row_height, library_row_spacers,
    search_entries,
};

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
    let request = NewSemanticProject::new(directory.to_path_buf(), "Library")
        .with_description(Some("Library tests".to_owned()))
        .with_creative_defaults(
            CreativeDefaults::new("16:9", "1080p", 24, "zh-CN").expect("creative defaults"),
        );
    runtime
        .block_on(handle.create_semantic_project(request))
        .expect("project created");
    directory.to_path_buf()
}

fn app_state(handle: &AppHandle, cx: &mut TestAppContext) -> Entity<AppState> {
    cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)))
}

fn write_entity(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, text: &str) {
    let path = WorkspacePath::parse(path).expect("entity path");
    runtime
        .block_on(handle.write_project_file(&path, text, None))
        .expect("entity written");
}

fn refresh(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
}

const WAIT_DEADLINE: Duration = Duration::from_secs(120);

fn pump(runtime: &tokio::runtime::Runtime) {
    runtime.block_on(async {
        tokio::time::sleep(Duration::from_millis(1)).await;
    });
}

fn wait_for_file(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    window: &mut gpui_kit::VisualTestContext,
    path: &str,
) -> String {
    let workspace_path = WorkspacePath::parse(path).expect("workspace path");
    let deadline = Instant::now() + WAIT_DEADLINE;
    loop {
        window.run_until_parked();
        if let Ok(bytes) = runtime.block_on(handle.read_project_file(&workspace_path)) {
            return String::from_utf8_lossy(&bytes).into_owned();
        }
        assert!(Instant::now() < deadline, "file {path} never appeared");
        pump(runtime);
    }
}

fn file_exists(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str) -> bool {
    let workspace_path = WorkspacePath::parse(path).expect("workspace path");
    runtime
        .block_on(handle.read_project_file(&workspace_path))
        .is_ok()
}

#[gpui_kit::test]
fn quick_create_writes_the_entity_and_selects_the_new_card(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (library, window) =
        cx.add_window_view(|window, cx| SemanticLibrary::new(state, window, cx));
    window.update(|window, cx| {
        library.update(cx, |library, cx| {
            library.begin_create(window, cx);
            library.set_create_name("Bakery", window, cx);
            library.set_create_kind(EntityCategory::Location, cx);
            library.submit_create(window, cx);
        });
    });
    let text = wait_for_file(&handle, &runtime, window, "entities/bakery.xml");
    assert!(text.contains("kind=\"location\""));
    assert!(text.contains("name=\"Bakery\""));
    let deadline = Instant::now() + WAIT_DEADLINE;
    loop {
        window.run_until_parked();
        if window.update(|_, cx| library.read(cx).selected_address() == Some("bakery")) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "created entity was never selected"
        );
        pump(&runtime);
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn dropped_images_import_into_media_and_create_entities(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let source = directory.path().join("portrait.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 120, 80, 255]))
        .save(&source)
        .expect("image fixture");
    let state = app_state(&handle, cx);
    let (library, window) =
        cx.add_window_view(|window, cx| SemanticLibrary::new(state, window, cx));
    window.update(|window, cx| {
        library.update(cx, |library, cx| {
            library.queue_images(std::slice::from_ref(&source), cx);
            library.import_batch(window, cx);
        });
    });
    let text = wait_for_file(&handle, &runtime, window, "entities/portrait.xml");
    assert!(text.contains("media/imports/portrait-primary.png"));
    assert!(file_exists(
        &handle,
        &runtime,
        "media/imports/portrait-primary.png"
    ));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn selected_library_cards_add_to_canvas_in_library_order(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(
        &handle,
        &runtime,
        "entities/inn.xml",
        "<entity id=\"inn\" kind=\"location\" name=\"Inn\"><variant id=\"default\" name=\"Night\"><desc /></variant></entity>",
    );
    write_entity(
        &handle,
        &runtime,
        "entities/alpha.xml",
        "<entity id=\"alpha\" kind=\"character\" name=\"Alpha\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>",
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (library, window) =
        cx.add_window_view(|window, cx| SemanticLibrary::new(state, window, cx));
    let captured = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let subscription = {
        let captured = captured.clone();
        window.update(|_, cx| {
            cx.subscribe(&library, move |_, event: &SemanticLibraryEvent, _| {
                if let SemanticLibraryEvent::AddToCanvas { addresses } = event {
                    *captured.borrow_mut() = addresses.clone();
                }
            })
        })
    };
    window.update(|window, cx| {
        library.update(cx, |library, cx| {
            library.select_with_modifiers("inn", true, false, cx);
            library.select_with_modifiers("alpha", true, true, cx);
            assert_eq!(
                library.drag_addresses("inn"),
                vec!["alpha".to_owned(), "inn".to_owned()]
            );
            library.add_selection_to_canvas(cx);
        });
        window.refresh();
    });
    assert_eq!(
        *captured.borrow(),
        vec!["alpha".to_owned(), "inn".to_owned()]
    );
    drop(subscription);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn inspector_title_drag_uses_the_single_selected_address(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("linxiao", window, cx);
        });
    });
    let drag =
        window.update(|_, cx| inspector.read_with(cx, |inspector, cx| inspector.selected_drag(cx)));
    let drag = drag.expect("selected drag");
    assert_eq!(drag.addresses(), ["linxiao"]);
    assert_eq!(drag.name(), "客栈");
    assert_eq!(drag.group(), LibraryEntryGroup::Entity);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn library_lists_only_global_rows_and_excludes_canvas_nodes(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write_entity(
        &handle,
        &runtime,
        "canvases/main/nodes/shot01.xml",
        "<image-gen id=\"shot01\" name=\"Shot\"><params provider=\"studio\" model=\"image-preview\" /><prompt>paint</prompt></image-gen>",
    );
    write_entity(
        &handle,
        &runtime,
        "docs/script.md",
        "---\nid: script\nkind: script\nname: Script\n---\n\n@{linxiao}\n",
    );
    refresh(&handle, &runtime);
    let state = app_state(&handle, cx);
    let snapshot = state
        .read_with(cx, |state, _| state.semantic_snapshot().cloned())
        .expect("semantic snapshot");
    let entries = entries_from_snapshot(&snapshot);
    let addresses = entries.iter().map(|entry| entry.address()).collect::<Vec<_>>();
    assert!(addresses.contains(&"linxiao"));
    assert!(addresses.contains(&"script"));
    assert!(!addresses.contains(&"shot01"));
    assert!(search_entries(&entries, "shot01").is_empty());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn library_filters_separate_entity_categories_and_search_supports_pinyin(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write_entity(
        &handle,
        &runtime,
        "entities/inn.xml",
        "<entity id=\"inn\" kind=\"location\" name=\"客栈\"><variant id=\"default\" name=\"夜\"><desc /></variant></entity>",
    );
    refresh(&handle, &runtime);
    let state = app_state(&handle, cx);
    let snapshot = state
        .read_with(cx, |state, _| state.semantic_snapshot().cloned())
        .expect("semantic snapshot");
    let entries = entries_from_snapshot(&snapshot);
    let characters = entries
        .iter()
        .filter(|entry| LibraryFilter::Characters.accepts(entry))
        .map(|entry| entry.address())
        .collect::<Vec<_>>();
    let locations = entries
        .iter()
        .filter(|entry| LibraryFilter::Locations.accepts(entry))
        .map(|entry| entry.address())
        .collect::<Vec<_>>();
    assert_eq!(characters, vec!["linxiao"]);
    assert_eq!(locations, vec!["inn"]);
    for query in ["客栈", "kezhan", "kz"] {
        let matches = search_entries(&entries, query);
        assert!(
            matches
                .iter()
                .any(|index| entries.get(*index).map(|entry| entry.address()) == Some("linxiao")),
            "query {query} did not match the inn"
        );
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn inspector_edits_category_variant_name_and_description(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("linxiao", window, cx);
            inspector.set_category_value(EntityCategory::Location, window, cx);
        });
    });
    let text = wait_for_text(
        &handle,
        &runtime,
        window,
        "entities/linxiao.xml",
        "kind=\"location\"",
    );
    assert!(text.contains("kind=\"location\""));
    wait_for_snapshot_text(
        &handle,
        &runtime,
        window,
        &inspector,
        "entities/linxiao.xml",
        "kind=\"location\"",
    );
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.edit_variant_name("Night", window, cx);
        });
    });
    let text = wait_for_text(
        &handle,
        &runtime,
        window,
        "entities/linxiao.xml",
        "name=\"Night\"",
    );
    assert!(text.contains("name=\"Night\""));
    wait_for_snapshot_text(
        &handle,
        &runtime,
        window,
        &inspector,
        "entities/linxiao.xml",
        "name=\"Night\"",
    );
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.edit_description("Rain soaked", window, cx);
        });
    });
    let text = wait_for_text(
        &handle,
        &runtime,
        window,
        "entities/linxiao.xml",
        "<desc>Rain soaked</desc>",
    );
    assert!(text.contains("<desc>Rain soaked</desc>"));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

fn wait_for_snapshot_text(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    window: &mut gpui_kit::VisualTestContext,
    inspector: &Entity<SemanticInspector>,
    path: &str,
    expected: &str,
) {
    let deadline = Instant::now() + WAIT_DEADLINE;
    loop {
        window.run_until_parked();
        let idle = window.update(|_, cx| !inspector.read(cx).is_saving());
        if idle
            && let Ok(snapshot) = handle.semantic_snapshot()
            && snapshot
                .text(path)
                .is_some_and(|text| text.contains(expected))
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "snapshot for {path} never contained {expected}"
        );
        pump(runtime);
    }
}

fn wait_for_text(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    window: &mut gpui_kit::VisualTestContext,
    path: &str,
    expected: &str,
) -> String {
    let workspace_path = WorkspacePath::parse(path).expect("workspace path");
    let deadline = Instant::now() + WAIT_DEADLINE;
    loop {
        window.run_until_parked();
        if let Ok(bytes) = runtime.block_on(handle.read_project_file(&workspace_path)) {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if text.contains(expected) {
                return text;
            }
        }
        assert!(
            Instant::now() < deadline,
            "file {path} never contained {expected}"
        );
        pump(runtime);
    }
}

#[gpui_kit::test]
fn renaming_an_id_moves_the_file_and_rewrites_references(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write_entity(
        &handle,
        &runtime,
        "entities/inn.xml",
        "<entity id=\"inn\" kind=\"location\" name=\"Inn\"><variant id=\"default\" name=\"Night\"><desc>@{linxiao}</desc></variant></entity>",
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("linxiao", window, cx);
            assert_eq!(inspector.reference_count_for_selected(cx), 1);
            inspector.rename_to("hero", window, cx);
        });
    });
    let deadline = Instant::now() + WAIT_DEADLINE;
    loop {
        window.run_until_parked();
        let message = window.update(|_, cx| {
            inspector.read_with(cx, |inspector, _| {
                inspector.last_error().map(|error| error.to_string())
            })
        });
        assert!(message.is_none(), "rename failed: {message:?}");
        if file_exists(&handle, &runtime, "entities/hero.xml") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "renamed entity file never appeared"
        );
        pump(&runtime);
    }
    let inn = wait_for_text(&handle, &runtime, window, "entities/inn.xml", "@{hero}");
    assert!(!inn.contains("@{linxiao}"));
    assert!(file_exists(&handle, &runtime, "entities/hero.xml"));
    assert!(!file_exists(&handle, &runtime, "entities/linxiao.xml"));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn sending_to_the_assistant_emits_the_canonical_reference(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    let reference = std::rc::Rc::new(std::cell::RefCell::new(None));
    let captured = reference.clone();
    let subscription = window.update(|_, cx| {
        cx.subscribe(
            &inspector,
            move |_, event: &ui::workspace::semantic_inspector::SemanticInspectorEvent, _| {
                match event {
                    ui::workspace::semantic_inspector::SemanticInspectorEvent::SendToAssistant {
                        reference,
                    } => *captured.borrow_mut() = Some(reference.clone()),
                    _ => {}
                }
            },
        )
    });
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("linxiao", window, cx);
            inspector.send_to_assistant(cx);
        });
    });
    assert_eq!(reference.borrow().as_deref(), Some("@{linxiao}"));
    drop(subscription);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn quick_create_uses_the_project_pinyin_id(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (library, window) =
        cx.add_window_view(|window, cx| SemanticLibrary::new(state, window, cx));
    window.update(|window, cx| {
        library.update(cx, |library, cx| {
            library.begin_create(window, cx);
            library.set_create_name("林霄", window, cx);
            library.submit_create(window, cx);
        });
    });
    let text = wait_for_file(&handle, &runtime, window, "entities/linxiao.xml");
    assert!(text.contains("name=\"林霄\""));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn relinking_a_broken_reference_repairs_one_card_or_all_references(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write_entity(
        &handle,
        &runtime,
        "entities/inn.xml",
        "<entity id=\"inn\" kind=\"location\" name=\"Inn\"><variant id=\"default\" name=\"Night\"><desc>@{missing}</desc></variant></entity>",
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("inn", window, cx);
            inspector.begin_relink(0, window, cx);
            inspector.choose_relink_target("linxiao".to_owned(), cx);
            inspector.apply_relink(app::SemanticRelinkScope::Card, window, cx);
        });
    });
    let repaired = wait_for_text(&handle, &runtime, window, "entities/inn.xml", "@{linxiao}");
    assert!(!repaired.contains("@{missing}"));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn setting_a_primary_media_moves_it_first(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(
        &handle,
        &runtime,
        "entities/linxiao.xml",
        "<entity id=\"linxiao\" kind=\"character\" name=\"Lin\"><variant id=\"default\" name=\"Base\"><desc /><media id=\"primary\" src=\"media/imports/a.png\" name=\"A\" /><media id=\"costume\" src=\"media/imports/b.png\" name=\"B\" /></variant></entity>",
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (inspector, window) =
        cx.add_window_view(|window, cx| SemanticInspector::new(state, window, cx));
    window.update(|window, cx| {
        inspector.update(cx, |inspector, cx| {
            inspector.select("linxiao", window, cx);
            inspector.select_media("costume", false, cx);
            inspector.set_primary_media(window, cx);
        });
    });
    let deadline = Instant::now() + WAIT_DEADLINE;
    loop {
        window.run_until_parked();
        if let Ok(bytes) = runtime.block_on(
            handle.read_project_file(&WorkspacePath::parse("entities/linxiao.xml").expect("path")),
        ) {
            let text = String::from_utf8_lossy(&bytes);
            let costume = text.find("id=\"costume\"");
            let primary = text.find("id=\"primary\"");
            if let (Some(costume), Some(primary)) = (costume, primary)
                && costume < primary
            {
                runtime.block_on(harness.shutdown()).expect("test shutdown");
                return;
            }
        }
        assert!(
            Instant::now() < deadline,
            "costume media never became primary"
        );
        pump(&runtime);
    }
}

#[gpui_kit::test]
fn quick_create_suffixes_an_existing_id(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(
        &handle,
        &runtime,
        "entities/bakery.xml",
        "<entity id=\"bakery\" kind=\"prop\" name=\"Bakery\"><variant id=\"default\" name=\"Bakery\"><desc /></variant></entity>",
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (library, window) =
        cx.add_window_view(|window, cx| SemanticLibrary::new(state, window, cx));
    window.update(|window, cx| {
        library.update(cx, |library, cx| {
            library.begin_create(window, cx);
            library.set_create_name("Bakery", window, cx);
            library.submit_create(window, cx);
        });
    });
    let text = wait_for_file(&handle, &runtime, window, "entities/bakery-2.xml");
    assert!(text.contains("name=\"Bakery\""));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn grid_columns_follow_panel_width_and_last_rows_keep_column_width() {
    let gap = px(12.);
    assert_eq!(library_grid_columns(px(220.), gap), 2);
    assert_eq!(library_grid_columns(px(300.), gap), 2);
    assert_eq!(library_grid_columns(px(419.), gap), 2);
    assert_eq!(library_grid_columns(px(420.), gap), 3);
    assert_eq!(library_grid_columns(px(900.), gap), 3);
    assert_eq!(library_row_spacers(0, 3, 2), 0);
    assert_eq!(library_row_spacers(1, 3, 2), 1);
    assert_eq!(library_row_spacers(0, 4, 2), 0);
    assert_eq!(library_row_spacers(1, 4, 2), 0);
    assert_eq!(library_row_spacers(1, 5, 3), 1);
    assert_eq!(library_row_spacers(2, 7, 3), 2);
}

#[test]
fn card_and_row_heights_are_whole_pixel_and_token_derived() {
    let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
    let card_height = library_card_height(&theme);
    let row_height = library_row_height(&theme);
    assert!(card_height > px(100.));
    assert_eq!(card_height, card_height.ceil());
    assert!(row_height > card_height);
}

#[test]
fn empty_library_uses_the_page_empty_state() {
    assert_eq!(library_empty_state_variant(false), EmptyStateVariant::Page);
    assert_eq!(library_empty_state_variant(true), EmptyStateVariant::Inline);
}

#[test]
fn filter_and_search_ids_stay_stable() {
    assert_eq!(LIBRARY_SEARCH_ID, "semantic-library-search");
    assert_eq!(
        library_filter_id(LibraryFilter::All).to_string(),
        "semantic-library-filter-all"
    );
    assert_eq!(
        library_filter_id(LibraryFilter::OtherEntities).to_string(),
        "semantic-library-filter-other-entities"
    );
    assert_eq!(
        library_filter_id(LibraryFilter::Documents).to_string(),
        "semantic-library-filter-documents"
    );
}

#[gpui_kit::test]
fn narrow_panel_keeps_equal_card_widths_and_deterministic_height(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    for (id, kind) in [
        ("alpha", "character"),
        ("beta", "location"),
        ("gamma", "prop"),
    ] {
        write_entity(
            &handle,
            &runtime,
            &format!("entities/{id}.xml"),
            &format!(
                "<entity id=\"{id}\" kind=\"{kind}\" name=\"{id}\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>"
            ),
        );
    }
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (_library, window) =
        cx.add_window_view(|window, cx| SemanticLibrary::new(state, window, cx));
    window.simulate_resize(size(px(300.), px(700.)));
    for _ in 0..3 {
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
    }
    let cards = window.update(|window, _| {
        ["alpha", "beta", "gamma"]
            .into_iter()
            .map(|address| window.find(format!("semantic-library-card-{address}")))
            .collect::<Vec<_>>()
    });
    let width = cards[0].bounds().size.width;
    let height = cards[0].bounds().size.height;
    for card in &cards {
        assert_eq!(card.bounds().size.width, width);
        assert_eq!(card.bounds().size.height, height);
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn clear_filters_restores_all_entries_and_clears_the_search(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_entity(&handle, &runtime, "entities/linxiao.xml", ENTITY_XML);
    write_entity(
        &handle,
        &runtime,
        "entities/inn.xml",
        "<entity id=\"inn\" kind=\"location\" name=\"Inn\"><variant id=\"default\" name=\"Night\"><desc /></variant></entity>",
    );
    refresh(&handle, &runtime);
    install_test_theme(cx);
    let state = app_state(&handle, cx);
    let (library, window) =
        cx.add_window_view(|window, cx| SemanticLibrary::new(state, window, cx));
    window.update(|window, cx| {
        library.update(cx, |library, cx| {
            library.set_filter(LibraryFilter::Characters, cx);
            library.set_query("zzzz-no-match", window, cx);
            assert!(library.visible_entries(cx).is_empty());
            assert_eq!(library.filter(), LibraryFilter::Characters);
            library.clear_filters(window, cx);
            assert_eq!(library.filter(), LibraryFilter::All);
            assert_eq!(library.visible_entries(cx).len(), 2);
        });
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
