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
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{ClickOptions, TestWindowExt as _};
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, point, px, size};
use theme::{ThemePreference, ThemeRegistry};

use ui::state::{AppState, UiPreferences};
use ui::workspace::WorkspaceShell;
use ui::workspace::project_trash::TrashFilter;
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

fn activate_button(window: &mut VisualTestContext, id: &'static str) {
    window.update(|window, cx| {
        window.render_frame(cx);
        for _ in 0..80 {
            window.focus_next(cx);
            window.render_frame(cx);
            if window.try_find(id).and_then(|snapshot| snapshot.focused()) == Some(true) {
                window.press("space", cx);
                return;
            }
        }
        panic!("could not focus {id}");
    });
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

fn open_trash_panel(shell: &Entity<WorkspaceShell>, window: &mut VisualTestContext) {
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_trash(window, cx));
        window.draw(cx).clear(cx);
    });
}

#[test]
fn workspace_key_bindings_include_history_and_trash() {
    let bindings = workspace_key_bindings();
    assert!(
        bindings
            .iter()
            .any(|(keys, _, _)| *keys == "secondary-shift-h")
    );
    assert!(
        bindings
            .iter()
            .any(|(keys, _, _)| *keys == "secondary-shift-r")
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
    let (shell, window) = open_shell(&handle, cx);
    window.update(|window, cx| {
        window.resize(size(px(960.), px(700.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_version_history(window, cx));
        window.draw(cx).clear(cx);
    });
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .project_history_panel()
                .read(cx)
                .entry_count()
                >= 5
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
    write_file(&handle, &runtime, "docs/panel.md", "panel");
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.project_history_panel().update(cx, |panel, cx| {
                panel.set_checkpoint_title("From panel", window, cx);
                panel.create_checkpoint(window, cx);
            });
        });
    });
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .project_history_panel()
                .read(cx)
                .entry_count()
                >= 6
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
        page.entries().first().map(|entry| entry.commit().title()),
        Some("Checkpoint: From panel")
    );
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
    let (shell, window) = open_shell(&handle, cx);
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_version_history(window, cx));
        window.draw(cx).clear(cx);
    });
    wait_for(window, &runtime, |window| {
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
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .project_history_panel()
                .read(cx)
                .plan()
                .is_some()
        })
    });
    window.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell
                .project_history_panel()
                .update(cx, |panel, cx| panel.restore_project(cx));
        });
    });
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .project_history_panel()
                .read(cx)
                .is_restored()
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
    wait_for(window, &runtime, |window| {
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
fn history_restores_a_single_selected_file(cx: &mut TestAppContext) {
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
    let (shell, window) = open_shell(&handle, cx);
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_version_history(window, cx));
        window.draw(cx).clear(cx);
    });
    wait_for(window, &runtime, |window| {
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
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .project_history_panel()
                .read(cx)
                .plan()
                .is_some()
        })
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        window.hover("project-history-change-entities/inn.xml", cx);
        window.click("project-history-change-restore-entities/inn.xml", cx);
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
    });
    activate_button(window, "project-history-restore-file-primary");
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| {
            shell
                .read(cx)
                .project_history_panel()
                .read(cx)
                .is_restored()
        })
    });
    let path = WorkspacePath::parse("entities/inn.xml").expect("entity path");
    let restored = runtime
        .block_on(handle.read_project_file(&path))
        .expect("entity read");
    assert_eq!(String::from_utf8_lossy(&restored), ENTITY_V1);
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
    let (shell, window) = open_shell(&handle, cx);
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
        shell.update(cx, |shell, cx| shell.open_trash(window, cx));
        window.draw(cx).clear(cx);
    });
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| shell.read(cx).project_trash_panel().read(cx).entry_count() == 1)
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
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| shell.read(cx).project_trash_panel().read(cx).entry_count() == 0)
    });
    assert!(directory.path().join("media/imports/old.png").is_file());

    write_file(&handle, &runtime, "media/imports/new.png", "new image");
    trash_media(&handle, &runtime, "media/imports/new.png", "new image");
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| shell.read(cx).project_trash_panel().read(cx).entry_count() == 1)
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
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(window.try_find("project-trash-purge-primary").is_some());
        window.press("escape", cx);
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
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
    activate_button(window, "project-trash-purge-primary");
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| shell.read(cx).project_trash_panel().read(cx).entry_count() == 0)
    });
    assert!(!directory.path().join("media/imports/new.png").exists());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

fn trash_media(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, bytes: &str) {
    trash_media_with(handle, runtime, path, bytes, TrashReason::Replaced);
}

fn trash_media_with(
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    path: &str,
    bytes: &str,
    reason: TrashReason,
) {
    let path = WorkspacePath::parse(path).expect("media path");
    let request = MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
        path,
        FileRevision::from_bytes(bytes.as_bytes()),
        reason,
    ));
    runtime
        .block_on(handle.trash_media(request, Default::default()))
        .expect("media trashed");
}

fn trash_row_id(id: &app::TrashId) -> String {
    format!("project-trash-row-{}", id.as_str())
}

#[gpui_kit::test]
fn status_bar_trash_count_updates_after_trash_changed(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    install_test_theme(cx);
    let (shell, window) = open_shell(&handle, cx);
    window.update(|window, cx| {
        window.resize(size(px(1280.), px(800.)));
        window.bounds_changed(cx);
        window.draw(cx).clear(cx);
    });
    wait_for(window, &runtime, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("workspace-trash").is_some()
        })
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(shell.read(cx).trash_count(), 0);
        window.click("workspace-trash", cx);
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(shell.read(cx).trash_open());
        assert!(window.try_find("project-trash-overlay").is_some());
        window.click("workspace-trash", cx);
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(!shell.read(cx).trash_open());
    });
    write_file(&handle, &runtime, "media/imports/badge.png", "badge image");
    trash_media(&handle, &runtime, "media/imports/badge.png", "badge image");
    let mut reached = false;
    for _ in 0..300 {
        window
            .cx
            .background_executor
            .advance_clock(Duration::from_millis(25));
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
        });
        window.run_until_parked();
        if window.update(|_, cx| shell.read(cx).trash_count() == 1) {
            reached = true;
            break;
        }
    }
    assert!(reached, "trash count did not update after TrashChanged");
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn trash_panel_filter_counts_and_rows_follow_the_selected_filter(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "media/imports/old-take.png", "take bytes");
    write_file(&handle, &runtime, "media/imports/old.png", "old bytes");
    write_file(&handle, &runtime, "media/imports/treatment-notes.md", "# notes");
    trash_media_with(
        &handle,
        &runtime,
        "media/imports/old-take.png",
        "take bytes",
        TrashReason::TakeSuperseded,
    );
    trash_media_with(
        &handle,
        &runtime,
        "media/imports/old.png",
        "old bytes",
        TrashReason::Replaced,
    );
    trash_media_with(
        &handle,
        &runtime,
        "media/imports/treatment-notes.md",
        "# notes",
        TrashReason::Manual,
    );
    install_test_theme(cx);
    let (shell, window) = open_shell(&handle, cx);
    open_trash_panel(&shell, window);
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| shell.read(cx).project_trash_panel().read(cx).entry_count() == 3)
    });
    let ids = window.update(|window, cx| {
        window.render_frame(cx);
        let panel = shell.read(cx).project_trash_panel().read(cx);
        assert_eq!(panel.filter_count(TrashFilter::All), 3);
        assert_eq!(panel.filter_count(TrashFilter::Candidates), 1);
        assert_eq!(panel.filter_count(TrashFilter::Media), 1);
        assert_eq!(panel.filter_count(TrashFilter::Other), 1);
        panel.entry_ids()
    });
    wait_for(window, &runtime, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            ids.iter().all(|id| window.try_find(trash_row_id(id)).is_some())
        })
    });
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.project_trash_panel().update(cx, |panel, cx| {
                panel.set_filter(TrashFilter::Media, cx);
            });
        });
        window.render_frame(cx);
        assert_eq!(
            shell.read(cx).project_trash_panel().read(cx).filter(),
            TrashFilter::Media
        );
    });
    wait_for(window, &runtime, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            ids.iter()
                .filter(|id| window.try_find(trash_row_id(id)).is_some())
                .count()
                == 1
        })
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn trash_panel_multi_select_supports_select_all_and_shift_range(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    for index in 0..3 {
        let path = format!("media/imports/take-{index}.png");
        let bytes = format!("take-{index} bytes");
        write_file(&handle, &runtime, &path, &bytes);
        trash_media(&handle, &runtime, &path, &bytes);
    }
    install_test_theme(cx);
    let (shell, window) = open_shell(&handle, cx);
    open_trash_panel(&shell, window);
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| shell.read(cx).project_trash_panel().read(cx).entry_count() == 3)
    });
    let ids = window.update(|_, cx| {
        shell.read(cx).project_trash_panel().read(cx).entry_ids()
    });
    wait_for(window, &runtime, |window| {
        window.update(|window, cx| {
            window.render_frame(cx);
            ids.iter().all(|id| window.try_find(trash_row_id(id)).is_some())
        })
    });
    let first = trash_row_id(&ids[0]);
    let second = trash_row_id(&ids[1]);
    let third = trash_row_id(&ids[2]);
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click_at(first.clone(), point(px(6.), px(6.)), cx);
    });
    window.update(|_, cx| {
        let panel = shell.read(cx).project_trash_panel().read(cx);
        assert_eq!(panel.selected_count(), 1);
        assert_eq!(panel.focused_entry_id(), Some(&ids[0]));
    });
    let select_all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    window.update(|window, cx| {
        window.render_frame(cx);
        window.press(select_all, cx);
    });
    window.update(|_, cx| {
        let panel = shell.read(cx).project_trash_panel().read(cx);
        assert_eq!(panel.selected_count(), 3);
    });
    let shift = gpui_kit::Modifiers {
        shift: true,
        ..Default::default()
    };
    window.update(|window, cx| {
        window.render_frame(cx);
        let offset = point(px(6.), px(6.));
        window.click_with_options(
            second.clone(),
            ClickOptions::new().with_offset(offset),
            cx,
        );
        window.click_with_options(
            third.clone(),
            ClickOptions::new().with_offset(offset).with_modifiers(shift),
            cx,
        );
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        let panel = shell.read(cx).project_trash_panel().read(cx);
        assert_eq!(panel.selected_count(), 2);
        assert_ne!(window.find(first).selected(), Some(true));
        assert_eq!(window.find(second).selected(), Some(true));
        assert_eq!(window.find(third).selected(), Some(true));
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn empty_trash_cancel_does_not_call_the_app(cx: &mut TestAppContext) {
    let runtime = start_runtime();
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write_file(&handle, &runtime, "media/imports/keep.png", "keep bytes");
    trash_media(&handle, &runtime, "media/imports/keep.png", "keep bytes");
    install_test_theme(cx);
    let (shell, window) = open_shell(&handle, cx);
    open_trash_panel(&shell, window);
    wait_for(window, &runtime, |window| {
        window.update(|_, cx| shell.read(cx).project_trash_panel().read(cx).entry_count() == 1)
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("project-trash-purge-all").is_some());
        window.click("project-trash-purge-all", cx);
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(window.try_find("project-trash-purge-primary").is_some());
        window.click("project-trash-purge-cancel", cx);
    });
    window.run_until_parked();
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
        assert_eq!(
            shell.read(cx).project_trash_panel().read(cx).entry_count(),
            1
        );
    });
    let page = runtime.block_on(async {
        handle
            .project_trash(app::TrashQuery::new())
            .expect("trash task")
            .result()
            .await
            .expect("trash page")
    });
    assert_eq!(page.entries().len(), 1);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
