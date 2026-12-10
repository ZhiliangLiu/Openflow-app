use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use app::test_support::TestAppHarness;
use app::{
    AppHandle, CheckpointOrigin, CreativeDefaults, FileRevision, HistoryQuery, MediaTrashCandidate,
    MediaTrashRequest, NewSemanticProject, TrashReason, WorkspacePath,
};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};
use theme::{ThemePreference, ThemeRegistry};

use ui::state::{AppState, UiPreferences};
use ui::workspace::WorkspaceShell;
use ui::workspace::workspace::workspace_key_bindings;

const ENTITY_V1: &str = "<entity id=\"inn\" kind=\"location\" name=\"Inn\"><variant id=\"default\" name=\"Rainy\"><desc>Old door.</desc></variant></entity>\n";
const ENTITY_V2: &str = "<entity id=\"inn\" kind=\"location\" name=\"Inn\"><variant id=\"default\" name=\"Rainy\"><desc>New door.</desc></variant></entity>\n";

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
    let request = NewSemanticProject::new(directory.to_path_buf(), "History")
        .with_creative_defaults(
            CreativeDefaults::new("16:9", "1080p", 24, "en").expect("creative defaults"),
        );
    runtime
        .block_on(handle.create_semantic_project(request))
        .expect("project created");
    directory.to_path_buf()
}

fn write_file(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, text: &str) {
    let path = WorkspacePath::parse(path).expect("workspace path");
    runtime
        .block_on(handle.write_project_file(&path, text, None))
        .expect("file written");
}

fn overwrite_file(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    directory: &Path,
    path: &str,
    text: &str,
) {
    let current = std::fs::read(directory.join(path)).expect("current file");
    let revision = FileRevision::from_bytes(&current);
    let path = WorkspacePath::parse(path).expect("workspace path");
    runtime
        .block_on(handle.write_project_file(&path, text, Some(revision)))
        .expect("file overwritten");
}

fn automatic_checkpoint(handle: &AppHandle, runtime: &tokio::runtime::Runtime) {
    let epoch = handle.project_epoch().expect("project epoch");
    runtime
        .block_on(handle.checkpoint_before_agent_edit(epoch, Default::default()))
        .expect("automatic checkpoint")
        .expect("automatic commit");
}

fn manual_checkpoint(handle: &AppHandle, runtime: &tokio::runtime::Runtime, title: &str) {
    runtime
        .block_on(
            handle
                .checkpoint_project(title.to_owned())
                .expect("checkpoint handle")
                .result(),
        )
        .expect("manual checkpoint")
        .expect("manual commit");
}

fn open_shell<'a>(
    handle: &AppHandle,
    cx: &'a mut TestAppContext,
) -> (Entity<WorkspaceShell>, &'a mut VisualTestContext) {
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
    let prefs = cx.update(|cx| cx.new(|cx| UiPreferences::new(handle.clone(), None, cx)));
    let slot = Rc::new(RefCell::new(None));
    let shell_slot = slot.clone();
    let (_, window) = cx.add_window_view(move |window, cx| {
        let shell = cx.new(|cx| WorkspaceShell::new(state.clone(), prefs.clone(), window, cx));
        *shell_slot.borrow_mut() = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = slot.borrow().clone().expect("workspace shell");
    (shell, window)
}

fn wait_for(
    window: &mut VisualTestContext,
    runtime: &tokio::runtime::Runtime,
    mut ready: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for _ in 0..500 {
        window.run_until_parked();
        if ready(window) {
            return;
        }
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
        });
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("condition was not reached");
}

#[test]
fn workspace_key_bindings_include_history_and_trash() {
    let bindings = workspace_key_bindings();
    assert!(
        bindings
            .iter()
            .any(|(keys, _)| *keys == "secondary-shift-h")
    );
    assert!(
        bindings
            .iter()
            .any(|(keys, _)| *keys == "secondary-shift-r")
    );
}

#[gpui_kit::test]
fn history_collapses_consecutive_automatic_checkpoints(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "docs/one.md", "one");
    automatic_checkpoint(&handle, &runtime);
    write_file(&handle, &runtime, "docs/two.md", "two");
    automatic_checkpoint(&handle, &runtime);
    write_file(&handle, &runtime, "docs/three.md", "three");
    automatic_checkpoint(&handle, &runtime);
    write_file(&handle, &runtime, "docs/four.md", "four");
    manual_checkpoint(&handle, &runtime, "Milestone");
    install_test_theme(cx);
    let (shell, mut window) = open_shell(&handle, cx);
    window.update(|window, cx| {
        window.resize(size(px(960.), px(700.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_version_history(window, cx));
        window.draw(cx).clear(cx);
    });
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            let panel = shell.read(cx).project_history_panel().read(cx);
            if let Some(error) = panel.error_message() {
                eprintln!("history panel error: {error}");
            }
            panel.entry_count() >= 5
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("project-history-overlay").is_some());
        shell.read_with(cx, |shell, cx| {
            let panel = shell.project_history_panel().read(cx);
            assert_eq!(panel.automatic_run_count(), 1);
            assert_eq!(panel.entry_count(), 5);
            assert!(panel.visible_row_count() < panel.entry_count());
        });
        shell.update(cx, |shell, cx| {
            shell
                .project_history_panel()
                .update(cx, |panel, cx| panel.expand_automatic_runs(cx));
            assert_eq!(
                shell.project_history_panel().read(cx).visible_row_count(),
                6
            );
            shell
                .project_history_panel()
                .update(cx, |panel, cx| panel.collapse_automatic_runs(cx));
            assert_eq!(
                shell.project_history_panel().read(cx).visible_row_count(),
                3
            );
        });
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn history_restores_a_checkpoint_and_can_checkpoint_the_restore(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "entities/inn.xml", ENTITY_V1);
    manual_checkpoint(&handle, &runtime, "Before rewrite");
    overwrite_file(
        &handle,
        &runtime,
        directory.path(),
        "entities/inn.xml",
        ENTITY_V2,
    );
    manual_checkpoint(&handle, &runtime, "After rewrite");
    install_test_theme(cx);
    let (shell, mut window) = open_shell(&handle, cx);
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_version_history(window, cx));
        window.draw(cx).clear(cx);
    });
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .project_history_panel()
                .read(cx)
                .entry_count()
                >= 2
        })
    });
    window.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell
                .project_history_panel()
                .update(cx, |panel, cx| panel.select_entry(1, cx));
        });
    });
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            let panel = shell.read(cx).project_history_panel().read(cx);
            if let Some(error) = panel.error_message() {
                eprintln!("restore preview error: {error}");
            }
            eprintln!(
                "preview entries={} selected={:?} previewing={} plan={}",
                panel.entry_count(),
                panel
                    .selected_commit()
                    .map(|commit| commit.short().to_owned()),
                panel.is_previewing(),
                panel.plan().is_some()
            );
            panel.plan().is_some()
        })
    });
    window.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell
                .project_history_panel()
                .update(cx, |panel, cx| panel.restore_project(cx));
        });
    });
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            let panel = shell.read(cx).project_history_panel().read(cx);
            if let Some(error) = panel.error_message() {
                eprintln!("restore error: {error}");
            }
            eprintln!(
                "restore state restoring={} restored={} plan={}",
                panel.is_restoring(),
                panel.is_restored(),
                panel.plan().is_some()
            );
            panel.is_restored()
        })
    });
    let path = WorkspacePath::parse("entities/inn.xml").expect("entity path");
    let restored = runtime
        .block_on(handle.read_project_file(&path))
        .expect("entity read");
    assert_eq!(String::from_utf8_lossy(&restored), ENTITY_V1);
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.project_history_panel().update(cx, |panel, cx| {
                panel.create_restore_checkpoint(window, cx);
            });
        });
    });
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            !shell
                .read(cx)
                .project_history_panel()
                .read(cx)
                .is_restored()
        })
    });
    let page = runtime
        .block_on(
            handle
                .project_history(HistoryQuery::new(10))
                .expect("history handle")
                .result(),
        )
        .expect("history page");
    assert_eq!(
        page.entries().first().map(|entry| entry.origin()),
        Some(CheckpointOrigin::Restore)
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn trash_restores_an_entry_and_purge_requires_confirmation(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "media/imports/old.png", "old image");
    trash_media(&handle, &runtime, "media/imports/old.png", "old image");
    install_test_theme(cx);
    let (shell, mut window) = open_shell(&handle, cx);
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_trash(window, cx));
        window.draw(cx).clear(cx);
    });
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            let panel = shell.read(cx).project_trash_panel().read(cx);
            if let Some(error) = panel.error_message() {
                eprintln!("trash panel error: {error}");
            }
            eprintln!(
                "trash load entries={} loading={} bytes={}",
                panel.entry_count(),
                panel.is_loading(),
                panel.used_bytes()
            );
            panel.entry_count() == 1
        })
    });
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("project-trash-overlay").is_some());
        shell.read_with(cx, |shell, cx| {
            let panel = shell.project_trash_panel().read(cx);
            assert!(panel.used_bytes() >= "old image".len() as u64);
        });
        shell.update(cx, |shell, cx| {
            let id = shell
                .project_trash_panel()
                .read(cx)
                .selected_entry_id()
                .cloned();
            assert!(id.is_none());
            shell
                .project_trash_panel()
                .update(cx, |panel, cx| panel.select_entry(0, cx));
            let id = shell
                .project_trash_panel()
                .read(cx)
                .selected_entry_id()
                .cloned()
                .expect("selected trash entry");
            shell
                .project_trash_panel()
                .update(cx, |panel, cx| panel.restore_entry(id, cx));
        });
    });
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            let panel = shell.read(cx).project_trash_panel().read(cx);
            if let Some(error) = panel.error_message() {
                eprintln!("trash refresh error: {error}");
            }
            eprintln!(
                "trash after restore entries={} loading={} bytes={}",
                panel.entry_count(),
                panel.is_loading(),
                panel.used_bytes()
            );
            panel.entry_count() == 0
        })
    });
    assert!(directory.path().join("media/imports/old.png").is_file());

    write_file(&handle, &runtime, "media/imports/new.png", "new image");
    trash_media(&handle, &runtime, "media/imports/new.png", "new image");
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            let panel = shell.read(cx).project_trash_panel().read(cx);
            if let Some(error) = panel.error_message() {
                eprintln!("trash panel error: {error}");
            }
            eprintln!(
                "trash load entries={} loading={} bytes={}",
                panel.entry_count(),
                panel.is_loading(),
                panel.used_bytes()
            );
            panel.entry_count() == 1
        })
    });
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.project_trash_panel().update(cx, |panel, cx| {
                panel.confirm_purge(window, cx);
            });
        });
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("project-trash-purge-primary").is_some());
        window.press("escape", cx);
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.try_find("project-trash-purge-primary").is_none());
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.project_trash_panel().read(cx).entry_count(), 1);
        });
    });
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.project_trash_panel().update(cx, |panel, cx| {
                panel.confirm_purge(window, cx);
            });
        });
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert!(window.try_find("project-trash-purge-primary").is_some());
        window.click("project-trash-purge-primary", cx);
    });
    wait_for(&mut window, &runtime, |window| {
        window.update(|_, cx| {
            let panel = shell.read(cx).project_trash_panel().read(cx);
            if let Some(error) = panel.error_message() {
                eprintln!("trash refresh error: {error}");
            }
            eprintln!(
                "trash after restore entries={} loading={} bytes={}",
                panel.entry_count(),
                panel.is_loading(),
                panel.used_bytes()
            );
            panel.entry_count() == 0
        })
    });
    assert!(!directory.path().join("media/imports/new.png").exists());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

fn trash_media(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, bytes: &str) {
    let path = WorkspacePath::parse(path).expect("media path");
    let request = MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
        path,
        FileRevision::from_bytes(bytes.as_bytes()),
        TrashReason::Replaced,
    ));
    runtime
        .block_on(handle.trash_media(request, Default::default()))
        .expect("media trashed");
}
