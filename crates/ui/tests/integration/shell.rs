use std::path::{Path, PathBuf};
use std::time::Duration;

use app::test_support::TestAppHarness;
use app::{
    AppError, AppHandle, CreativeDefaults, ErrorCode, NewSemanticProject, SettingsPatch,
    WorkspacePath,
};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;
use theme::{ThemePreference, ThemeRegistry};

use ui::shell::menu_and_window::OpenProject;
use ui::shell::root::{AppShell, Route};
use ui::shell::single_instance::LaunchRequest;
use ui::state::{AppState, ErrorCenter, UiPreferences};

const ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
  </variant>
</entity>
"#;

const POSTER_XML: &str = r#"<image-gen id="poster" name="Poster">
  <params provider="studio" model="image-preview" aspect-ratio="16:9" />
  <prompt>paint a rainy doorway</prompt>
</image-gen>
"#;

const LEGACY_CANVAS: &[u8] = br#"{"toonflowCanvas":true,"nodes":[],"edges":[]}"#;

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

fn pump(runtime: &tokio::runtime::Runtime, window: &mut VisualTestContext, rounds: usize) {
    for _ in 0..rounds {
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
        });
    }
}

fn pump_until(
    runtime: &tokio::runtime::Runtime,
    window: &mut VisualTestContext,
    rounds: usize,
    mut condition: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for _ in 0..rounds {
        pump(runtime, window, 1);
        if condition(window) {
            return;
        }
    }
    panic!("the expected shell state did not arrive");
}

fn seed_recents(runtime: &tokio::runtime::Runtime, handle: &AppHandle, projects: &[(&Path, &str)]) {
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let entries = projects
        .iter()
        .map(|(directory, name)| {
            json!({
                "directory": directory.display().to_string(),
                "name": name,
                "lastOpenedAt": 1,
            })
        })
        .collect::<Vec<_>>();
    let patch = SettingsPatch::default().with_path(
        vec![
            "settings".to_owned(),
            "stores".to_owned(),
            "openflow.projectList".to_owned(),
        ],
        json!({ "projectList": entries }),
    );
    runtime
        .block_on(handle.update_settings(settings.revision().clone(), patch))
        .expect("recent projects seeded");
}

fn create_project(handle: &AppHandle, runtime: &tokio::runtime::Runtime, directory: &Path) {
    let request = NewSemanticProject::new(directory.to_path_buf(), "Shell Project")
        .with_creative_defaults(CreativeDefaults::default());
    runtime
        .block_on(handle.create_semantic_project(request))
        .expect("project created");
}

fn write_entity(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    let path = WorkspacePath::parse("entities/linxiao.xml").expect("entity path");
    runtime
        .block_on(handle.write_project_file(&path, ENTITY_XML, None))
        .expect("entity written");
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
}

fn canonical_directory(directory: &Path) -> PathBuf {
    std::fs::canonicalize(directory).expect("canonical directory")
}

fn tree_entries(root: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let mut entries = Vec::new();
    collect_tree(root, root, &mut entries);
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    entries
}

fn collect_tree(root: &Path, directory: &Path, entries: &mut Vec<(String, Option<Vec<u8>>)>) {
    let listing = std::fs::read_dir(directory).expect("tree directory");
    for entry in listing {
        let entry = entry.expect("tree entry");
        let file_type = entry.file_type().expect("tree entry type");
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .expect("tree path inside root")
            .display()
            .to_string();
        if file_type.is_dir() {
            entries.push((format!("{relative}/"), None));
            collect_tree(root, &path, entries);
        } else if file_type.is_file() {
            let bytes = std::fs::read(&path).expect("tree file");
            entries.push((relative, Some(bytes)));
        }
    }
}

fn copy_tree(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("copy target");
    let entries = std::fs::read_dir(source).expect("copy source");
    for entry in entries {
        let entry = entry.expect("copy entry");
        let file_type = entry.file_type().expect("copy entry type");
        let destination = target.join(entry.file_name());
        if file_type.is_dir() {
            copy_tree(&entry.path(), &destination);
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), destination).expect("copy file");
        }
    }
}

fn legacy_directory() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("legacy directory");
    std::fs::write(directory.path().join("storyboard.json"), LEGACY_CANVAS).expect("legacy canvas");
    directory
}

fn open_shell<'app>(
    cx: &'app mut TestAppContext,
    handle: &AppHandle,
    workspace_argument: Option<PathBuf>,
    single: Option<tokio::sync::mpsc::Receiver<LaunchRequest>>,
) -> (
    Entity<AppState>,
    Entity<ErrorCenter>,
    Entity<AppShell>,
    &'app mut VisualTestContext,
) {
    install_test_theme(cx);
    let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let errors = cx.update(|cx| cx.new(ErrorCenter::new));
    cx.update(|cx| ErrorCenter::install_global(errors.clone(), cx));
    let state = app_state.clone();
    let preferences = prefs.clone();
    let error_center = errors.clone();
    let mut shell_slot = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        let shell = cx.new(|cx| {
            AppShell::new(
                state,
                preferences,
                error_center,
                single,
                workspace_argument,
                window,
                cx,
            )
        });
        shell_slot = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = shell_slot.expect("shell view");
    window.update(|window, _| window.activate_window());
    (app_state, errors, shell, window)
}

fn project_is_open(
    app_state: &Entity<AppState>,
    window: &mut VisualTestContext,
    directory: &Path,
) -> bool {
    let directory = canonical_directory(directory);
    window.update(|_, cx| {
        app_state
            .read(cx)
            .project()
            .is_some_and(|project| project.directory() == directory.as_path())
    })
}

fn registered_directories(runtime: &tokio::runtime::Runtime, handle: &AppHandle) -> Vec<PathBuf> {
    runtime
        .block_on(handle.list_projects())
        .expect("projects")
        .iter()
        .map(|project| project.directory().to_path_buf())
        .collect()
}

fn route_is(shell: &Entity<AppShell>, window: &mut VisualTestContext, route: Route) -> bool {
    window.update(|_, cx| shell.read(cx).current_route() == route)
}

fn dialog_visible(window: &mut VisualTestContext, id: &'static str) -> bool {
    window.update(|window, cx| {
        window.render_frame(cx);
        window.has_active_dialog(cx) && window.try_find(id).is_some()
    })
}

fn error_reported(
    errors: &Entity<ErrorCenter>,
    window: &mut VisualTestContext,
    code: &str,
) -> bool {
    window.update(|_, cx| {
        errors
            .read(cx)
            .items()
            .iter()
            .any(|item| item.error.code().as_str() == code)
    })
}

#[gpui_kit::test]
fn sidebar_search_trigger_keeps_its_field_id_and_platform_shortcut(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let project = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, project.path());
    runtime
        .block_on(handle.close_project())
        .expect("project closed");
    let (_app_state, _errors, shell, window) = open_shell(cx, &handle, None, None);
    pump_until(&runtime, window, 200, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("sidebar-search").is_some()
        })
    });
    window.update(|window, cx| window.render_frame(cx));
    let search = window.update(|window, _| window.find("sidebar-search"));
    assert!(search.visible());
    assert!(search.label().is_some_and(|label| !label.is_empty()));
    let shortcut_selector: &'static str = if cfg!(target_os = "macos") {
        "kbd:⌘K"
    } else {
        "kbd:Ctrl+K"
    };
    assert!(
        window.debug_bounds(shortcut_selector).is_some(),
        "the expanded search trigger shows the platform shortcut"
    );
    window.update(|_, cx| shell.update(cx, |shell, cx| shell.set_sidebar_collapsed(true, cx)));
    window.update(|window, cx| window.render_frame(cx));
    let collapsed = window.update(|window, _| window.find("sidebar-search"));
    assert!(collapsed.visible());
    let shortcut = if cfg!(target_os = "macos") {
        "⌘K"
    } else {
        "Ctrl+K"
    };
    assert!(
        collapsed
            .description()
            .is_some_and(|description| description.ends_with(shortcut)),
        "the collapsed search trigger keeps the shortcut in its tooltip"
    );
    assert!(window.debug_bounds(shortcut_selector).is_none());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn sidebar_footer_workspace_row_separates_from_the_navigation(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let project = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, project.path());
    runtime
        .block_on(handle.close_project())
        .expect("project closed");
    let (_app_state, _errors, _shell, window) = open_shell(cx, &handle, None, None);
    pump_until(&runtime, window, 200, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("sidebar-workspace-row").is_some()
        })
    });
    window.update(|window, cx| window.render_frame(cx));
    let search = window.update(|window, _| window.find("sidebar-search").bounds());
    let row = window.update(|window, _| window.find("sidebar-workspace-row").bounds());
    let settings = window.update(|window, _| window.find("sidebar-settings").bounds());
    assert!(row.origin.y > search.bottom());
    assert!(settings.origin.y >= row.origin.y);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn welcome_hides_the_sidebar_without_overwriting_the_collapsed_preference(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let project = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, project.path());
    runtime
        .block_on(handle.close_project())
        .expect("project closed");
    let (_app_state, _errors, shell, window) = open_shell(cx, &handle, None, None);
    pump_until(&runtime, window, 200, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("sidebar-search").is_some()
        })
    });
    window.update(|_, cx| shell.update(cx, |shell, cx| shell.set_sidebar_collapsed(true, cx)));
    window.update(|window, cx| window.render_frame(cx));
    assert!(window.update(|_, cx| shell.read(cx).sidebar_collapsed()));
    window.update(|_, cx| shell.update(cx, |shell, cx| shell.navigate(Route::Welcome, cx)));
    pump_until(&runtime, window, 200, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("welcome-new").is_some()
        })
    });
    window.update(|window, cx| window.render_frame(cx));
    assert!(window.update(|window, _| window.try_find("sidebar-toggle").is_none()));
    assert!(window.update(|window, _| window.try_find("sidebar-search").is_none()));
    assert!(window.update(|_, cx| shell.read(cx).sidebar_collapsed()));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn welcome_resume_offers_legacy_migration_once_without_side_effects(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let legacy = legacy_directory();
    let before = tree_entries(legacy.path());
    seed_recents(&runtime, &handle, &[(legacy.path(), "Legacy Storyboard")]);
    let registered_before = registered_directories(&runtime, &handle);
    let (app_state, _errors, shell, window) = open_shell(cx, &handle, None, None);

    window.update(|_, cx| shell.update(cx, |shell, cx| shell.navigate(Route::Welcome, cx)));
    pump_until(&runtime, window, 200, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("welcome-resume").is_some()
        })
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("welcome-resume", cx);
    });
    pump_until(&runtime, window, 200, |window| {
        dialog_visible(window, "project-legacy-migration-primary")
    });
    assert_eq!(
        window.update(|window, _| window.find_all("project-legacy-migration-primary").len()),
        1,
        "Welcome must present exactly one migration offer"
    );
    assert!(
        !window.update(|window, _| window
            .try_find("project-identity-conflict-primary")
            .is_some()),
        "a legacy folder must not offer an identity copy"
    );
    assert!(window.update(|_, cx| app_state.read(cx).project().is_none()));
    assert_eq!(
        registered_directories(&runtime, &handle),
        registered_before,
        "the refused legacy folder must not change the project registry"
    );
    assert_eq!(tree_entries(legacy.path()), before);
    assert!(!legacy.path().join(".openflow").exists());

    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("project-legacy-migration-cancel", cx);
    });
    pump(&runtime, window, 5);
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.update(|_, cx| app_state.read(cx).project().is_none()));
    assert_eq!(tree_entries(legacy.path()), before);

    std::fs::remove_file(legacy.path().join("storyboard.json")).expect("remove legacy canvas");
    create_project(&handle, &runtime, legacy.path());
    pump_until(&runtime, window, 200, |window| {
        project_is_open(&app_state, window, legacy.path())
    });
    assert_eq!(
        registered_directories(&runtime, &handle),
        vec![canonical_directory(legacy.path())]
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn launch_with_a_legacy_workspace_offers_migration_once(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let legacy = legacy_directory();
    let before = tree_entries(legacy.path());
    let args = ui::cli::CliArgs::parse_from([
        "--workspace",
        legacy.path().to_str().expect("legacy workspace path"),
    ])
    .expect("cli arguments");
    let (app_state, _errors, _shell, window) = open_shell(cx, &handle, args.workspace, None);

    pump_until(&runtime, window, 200, |window| {
        dialog_visible(window, "project-legacy-migration-primary")
    });
    assert_eq!(
        window.update(|window, _| window.find_all("project-legacy-migration-primary").len()),
        1,
        "a launch workspace must present exactly one migration offer"
    );
    assert!(window.update(|_, cx| app_state.read(cx).project().is_none()));
    assert!(registered_directories(&runtime, &handle).is_empty());
    assert_eq!(tree_entries(legacy.path()), before);
    assert!(!legacy.path().join(".openflow").exists());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn launch_with_a_semantic_workspace_opens_the_project(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    runtime
        .block_on(handle.close_project())
        .expect("project closed");
    let args = ui::cli::CliArgs::parse_from([
        "--workspace",
        directory.path().to_str().expect("workspace path"),
    ])
    .expect("cli arguments");
    let (app_state, _errors, shell, window) = open_shell(cx, &handle, args.workspace, None);

    pump_until(&runtime, window, 200, |window| {
        project_is_open(&app_state, window, directory.path())
            && route_is(&shell, window, Route::Workspace)
    });
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(
        registered_directories(&runtime, &handle),
        vec![canonical_directory(directory.path())]
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn previz_open_pose_studio_jumps_to_the_first_image_node_inspector(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let poster = WorkspacePath::parse("nodes/poster.xml").expect("poster path");
    runtime
        .block_on(handle.write_project_file(&poster, POSTER_XML, None))
        .expect("poster written");
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let (app_state, _errors, shell, window) = open_shell(cx, &handle, None, None);
    pump_until(&runtime, window, 400, |window| {
        project_is_open(&app_state, window, directory.path())
            && route_is(&shell, window, Route::Workspace)
            && window.update(|_, cx| {
                app_state
                    .read(cx)
                    .semantic_snapshot()
                    .is_some_and(|snapshot| snapshot.row("poster").is_some())
            })
    });
    window.update(|_, cx| {
        shell.update(cx, |shell, cx| shell.navigate(Route::Previz, cx));
    });
    pump_until(&runtime, window, 400, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            window
                .try_find("previz-open-pose-studio")
                .is_some_and(|button| button.disabled() != Some(true))
        })
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("previz-open-pose-studio", cx);
    });
    pump_until(&runtime, window, 400, |window| {
        route_is(&shell, window, Route::Workspace)
            && window.update(|_, cx| {
                shell.read(cx).workspace().is_some_and(|workspace| {
                    workspace.read(cx).inspector_selection(cx).as_deref() == Some("poster")
                })
            })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert!(window.try_find("pose-studio-adopt").is_some());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn second_instance_launch_uses_the_shared_open_handler(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let legacy = legacy_directory();
    let before = tree_entries(legacy.path());
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    let (app_state, _errors, shell, window) = open_shell(cx, &handle, None, Some(receiver));

    sender
        .try_send(LaunchRequest {
            workspace: Some(legacy.path().to_path_buf()),
            protocol_urls: Vec::new(),
        })
        .expect("second instance request");
    pump_until(&runtime, window, 200, |window| {
        dialog_visible(window, "project-legacy-migration-primary")
    });
    assert_eq!(
        window.update(|window, _| window.find_all("project-legacy-migration-primary").len()),
        1
    );
    assert!(window.update(|_, cx| app_state.read(cx).project().is_none()));
    assert!(registered_directories(&runtime, &handle).is_empty());
    assert_eq!(tree_entries(legacy.path()), before);
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("project-legacy-migration-cancel", cx);
    });
    pump(&runtime, window, 5);

    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    runtime
        .block_on(handle.close_project())
        .expect("project closed");
    sender
        .try_send(LaunchRequest {
            workspace: Some(directory.path().to_path_buf()),
            protocol_urls: Vec::new(),
        })
        .expect("second instance request");
    pump_until(&runtime, window, 200, |window| {
        project_is_open(&app_state, window, directory.path())
            && route_is(&shell, window, Route::Workspace)
    });
    assert_eq!(
        registered_directories(&runtime, &handle),
        vec![canonical_directory(directory.path())]
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn the_folder_picker_offers_migration_for_a_legacy_directory(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let legacy = legacy_directory();
    let before = tree_entries(legacy.path());
    let (app_state, _errors, _shell, window) = open_shell(cx, &handle, None, None);

    window.update(|window, cx| {
        window.render_frame(cx);
        window.dispatch_action(Box::new(OpenProject), cx);
    });
    pump_until(&runtime, window, 200, |window| {
        window.did_prompt_for_paths()
    });
    window.simulate_path_prompt_response(|_| Some(vec![legacy.path().to_path_buf()]));
    pump_until(&runtime, window, 200, |window| {
        dialog_visible(window, "project-legacy-migration-primary")
    });
    assert_eq!(
        window.update(|window, _| window.find_all("project-legacy-migration-primary").len()),
        1
    );
    assert!(window.update(|_, cx| app_state.read(cx).project().is_none()));
    assert!(registered_directories(&runtime, &handle).is_empty());
    assert_eq!(tree_entries(legacy.path()), before);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn a_plain_directory_is_refused_without_a_migration_offer(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("plain directory");
    let notes = directory.path().join("notes.json");
    std::fs::write(&notes, br#"{"version":2}"#).expect("plain file");
    let before = tree_entries(directory.path());
    let (app_state, errors, _shell, window) = open_shell(cx, &handle, None, None);

    window.update(|window, cx| {
        window.render_frame(cx);
        window.dispatch_action(Box::new(OpenProject), cx);
    });
    pump_until(&runtime, window, 200, |window| {
        window.did_prompt_for_paths()
    });
    window.simulate_path_prompt_response(|_| Some(vec![directory.path().to_path_buf()]));
    pump_until(&runtime, window, 200, |window| {
        error_reported(&errors, window, "project_model.unsupported_project")
    });
    assert!(
        !window.update(|window, cx| window.has_active_dialog(cx)),
        "an unsupported directory must not offer migration or a copy"
    );
    assert!(window.update(|_, cx| app_state.read(cx).project().is_none()));
    assert!(registered_directories(&runtime, &handle).is_empty());
    assert_eq!(tree_entries(directory.path()), before);
    assert!(!directory.path().join(".openflow").exists());

    std::fs::remove_file(&notes).expect("remove plain file");
    create_project(&handle, &runtime, directory.path());
    pump_until(&runtime, window, 200, |window| {
        project_is_open(&app_state, window, directory.path())
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn the_menu_open_picker_opens_a_semantic_project(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    runtime
        .block_on(handle.close_project())
        .expect("project closed");
    let (app_state, _errors, shell, window) = open_shell(cx, &handle, None, None);

    window.update(|window, cx| {
        window.render_frame(cx);
        window.dispatch_action(Box::new(OpenProject), cx);
    });
    pump_until(&runtime, window, 200, |window| {
        window.did_prompt_for_paths()
    });
    window.simulate_path_prompt_response(|_| Some(vec![directory.path().to_path_buf()]));
    pump_until(&runtime, window, 200, |window| {
        project_is_open(&app_state, window, directory.path())
            && route_is(&shell, window, Route::Workspace)
    });
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(
        registered_directories(&runtime, &handle),
        vec![canonical_directory(directory.path())]
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn identity_conflicts_keep_the_dialog_and_relocate_resumes_the_project(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let original = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, original.path());
    write_entity(&handle, &runtime);
    let copy = tempfile::tempdir().expect("copy directory");
    let copy_directory = copy.path().join("relocated");
    copy_tree(original.path(), &copy_directory);
    let copy_before = tree_entries(&copy_directory);
    let (app_state, _errors, shell, window) = open_shell(cx, &handle, None, None);
    pump_until(&runtime, window, 200, |window| {
        project_is_open(&app_state, window, original.path())
    });

    let open_copy = |window: &mut VisualTestContext| {
        window.update(|window, cx| {
            window.render_frame(cx);
            window.dispatch_action(Box::new(OpenProject), cx);
        });
        pump_until(&runtime, window, 200, |window| {
            window.did_prompt_for_paths()
        });
        window.simulate_path_prompt_response(|_| Some(vec![copy_directory.clone()]));
        pump_until(&runtime, window, 200, |window| {
            dialog_visible(window, "project-identity-conflict-primary")
        });
    };

    open_copy(window);
    assert!(
        window.update(|window, _| window.try_find("project-identity-relocate").is_some()),
        "the identity dialog offers the relocate action"
    );
    assert_eq!(
        window.update(|window, _| window.find_all("project-identity-conflict-primary").len()),
        1
    );
    assert!(project_is_open(&app_state, window, original.path()));
    assert_eq!(
        registered_directories(&runtime, &handle),
        vec![canonical_directory(original.path())]
    );
    assert_eq!(tree_entries(&copy_directory), copy_before);

    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("project-identity-conflict-cancel", cx);
    });
    pump(&runtime, window, 5);
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(project_is_open(&app_state, window, original.path()));
    assert_eq!(tree_entries(&copy_directory), copy_before);

    open_copy(window);
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("project-identity-relocate", cx);
    });
    pump_until(&runtime, window, 400, |window| {
        project_is_open(&app_state, window, &copy_directory)
            && route_is(&shell, window, Route::Workspace)
    });
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(
        registered_directories(&runtime, &handle),
        vec![canonical_directory(&copy_directory)]
    );
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    pump_until(&runtime, window, 400, |window| {
        window.update(|_, cx| {
            app_state
                .read(cx)
                .semantic_snapshot()
                .is_some_and(|snapshot| {
                    snapshot
                        .symbols()
                        .any(|symbol| symbol.file() == "entities/linxiao.xml")
                })
        })
    });
    assert!(
        original.path().join("entities/linxiao.xml").exists(),
        "relocating must leave the previous directory untouched"
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn window_close_confirms_a_document_save_conflict(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    let (_app_state, _errors, _shell, window) = open_shell(cx, &handle, None, None);
    assert!(
        window.simulate_close(),
        "a window without document conflicts must close without confirmation"
    );

    let path = WorkspacePath::parse("docs/conflict.md").expect("document path");
    runtime
        .block_on(handle.create_project_file(&path))
        .expect("document created");
    let document = runtime
        .block_on(handle.open_document(&path))
        .expect("document opened");
    std::fs::write(directory.path().join("docs/conflict.md"), b"external edit")
        .expect("external edit");
    let conflict =
        runtime.block_on(handle.save_document(document.id(), "local edit".to_owned(), None));
    assert!(
        conflict.is_err(),
        "the external edit must conflict with the local save"
    );

    assert!(
        !window.simulate_close(),
        "a document save conflict must require confirmation"
    );
    assert!(dialog_visible(window, "window-close-primary"));
    assert!(window.update(|window, _| window.try_find("close-discard").is_some()));
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("window-close-cancel", cx);
    });
    pump(&runtime, window, 5);
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn blocking_error_dialog_copies_the_full_report(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let (_app_state, errors, _shell, window) = open_shell(cx, &handle, None, None);
    let error = AppError::builder(ErrorCode::from_static("workspace.settings_corrupt")).build();
    let localized = ui::i18n::localize_error(&error);
    let expected = format!(
        "{}\n{}\n{}",
        localized.message, localized.code, localized.error_id
    );
    window.update(|_, cx| ErrorCenter::report("test.startup", error, cx));
    let key = window.update(|_, cx| {
        errors
            .read(cx)
            .items()
            .iter()
            .find(|item| item.blocking)
            .expect("blocking error")
            .key
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        window.click(format!("error-copy-{key}"), cx);
    });
    assert_eq!(
        window.read_from_clipboard().and_then(|item| item.text()),
        Some(expected)
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn error_toast_copies_the_full_report(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let (_app_state, errors, _shell, window) = open_shell(cx, &handle, None, None);
    let error = AppError::builder(ErrorCode::from_static("app.io")).build();
    let localized = ui::i18n::localize_error(&error);
    let expected = format!(
        "{}\n{}\n{}",
        localized.message, localized.code, localized.error_id
    );
    window.update(|_, cx| ErrorCenter::report("test.toast", error, cx));
    let key = window.update(|_, cx| {
        errors
            .read(cx)
            .items()
            .iter()
            .find(|item| item.error.code().as_str() == "app.io")
            .expect("toast error")
            .key
    });
    window.update(|window, cx| window.render_frame(cx));
    window
        .background_executor
        .advance_clock(Duration::from_millis(450));
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click(format!("error-toast-copy-{key}"), cx);
    });
    assert_eq!(
        window.read_from_clipboard().and_then(|item| item.text()),
        Some(expected)
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
