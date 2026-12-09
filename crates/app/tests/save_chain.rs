#[path = "../src/directories.rs"]
#[expect(
    dead_code,
    reason = "this test crate asserts on a subset of the platform directory helpers"
)]
mod directories;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use app::{
    App, AppConfig, AppEvent, AppEventDelivery, AppHandle, CanvasId, ExternalFileChange,
    PlatformPorts, ProjectLocation, SaveResolution,
};
use canvas::{CanvasCommand, CanvasDocument, CanvasSession, NodeId, Point, Viewport};
use logging::LogConfig;
use workspace::{FileRevision, SettingsStore, WorkspaceError, WorkspacePath, WorkspaceRoot};

const CANVAS: &[u8] = include_bytes!("../../canvas/tests/fixtures/legacy-canvas.json");
const SETTINGS: &str = include_str!("../../workspace/tests/fixtures/legacy-settings.json");
const CHILD_HOME: &str = "OPENFLOW_APP_SAVE_TEST_HOME";
const REGISTRY: &str = "openflow.projectList";

#[test]
fn legacy_project_save_chain() {
    let home = tempfile::tempdir().expect("temporary user home");
    let mut child = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "save_chain_child", "--nocapture"])
        .env("HOME", home.path())
        .env("LOCALAPPDATA", home.path().join("local-app-data"))
        .env(CHILD_HOME, home.path())
        .env_remove("OPENFLOW_DATA_DIR")
        .env_remove("OPENFLOW_LOG")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_STATE_HOME")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run save chain in an isolated process");

    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().expect("child status").is_none() {
        if Instant::now() >= deadline {
            child.kill().expect("stop hung save chain");
            child.wait().expect("reap hung save chain");
            panic!("save chain did not complete before deadline");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().expect("read child results");
    assert!(
        output.status.success(),
        "save chain failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn save_chain_child() {
    let Some(home) = std::env::var_os(CHILD_HOME).map(PathBuf::from) else {
        return;
    };
    let data = directory(&home, "data");
    let installation = directory(&home, "installation");
    let project = directory(&home, "first");
    let other = directory(&home, "second");
    let canvas_path = project.join("Canvas.json");
    fs::write(&canvas_path, CANVAS).expect("old canvas");
    fs::write(other.join("Canvas.json"), CANVAS).expect("second canvas");
    fs::write(
        data.join("settings.json"),
        SETTINGS.replace(
            "/Users/example/Projects/One",
            project
                .canonicalize()
                .expect("project path")
                .to_str()
                .expect("UTF-8 path"),
        ),
    )
    .expect("old settings");
    let original_settings = SettingsStore::open(&data)
        .await
        .expect("settings")
        .snapshot();
    let mut app = App::start(
        AppConfig::new(
            data.clone(),
            installation,
            LogConfig::new(data.join("logs"), "test").with_stderr(false),
        ),
        PlatformPorts::default(),
    )
    .await
    .expect("start app");
    let handle = app.handle();
    let path = WorkspacePath::parse("Canvas.json").expect("canvas path");
    let original = handle
        .open_canvas(&path)
        .await
        .expect("restore last project");
    let canvas = *original.id();
    assert_eq!(
        original.document().to_bytes().expect("unchanged bytes"),
        CANVAS
    );
    let alias = WorkspacePath::parse("canvas.json").expect("aliased path");
    if case_insensitive_alias(&canvas_path) {
        assert_eq!(
            handle
                .open_canvas(&alias)
                .await
                .expect("same entry via a case-insensitive alias")
                .id(),
            &canvas
        );
    } else {
        assert!(handle.open_canvas(&alias).await.is_err());
    }

    exercise_autosave(&handle, &canvas, &canvas_path).await;
    handle.close_project().await.expect("close saved project");
    let store = SettingsStore::open(&data).await.expect("settings");
    store
        .reload()
        .await
        .expect("read persisted project registry");
    let settings = store.snapshot();
    assert_eq!(settings["unknownRoot"], original_settings["unknownRoot"]);
    let registry = &settings["settings"]["stores"][REGISTRY];
    let old_registry = &original_settings["settings"]["stores"][REGISTRY];
    assert!(registry["project"].is_null());
    assert_eq!(registry["sceneList"], old_registry["sceneList"]);
    assert_eq!(
        registry["projectList"][0]["extra"],
        old_registry["projectList"][0]["extra"]
    );
    assert_eq!(
        registry["unknownRegistryField"],
        old_registry["unknownRegistryField"]
    );
    assert_eq!(
        handle
            .canvas_view(&canvas)
            .expect_err("closed project has no canvases")
            .code()
            .as_str(),
        "app.no_project"
    );
    assert_eq!(
        handle
            .apply_canvas(&canvas, viewport(0.0))
            .await
            .expect_err("closed project rejects edits")
            .code()
            .as_str(),
        "app.no_project"
    );

    handle
        .open_project(ProjectLocation::new(project.clone()))
        .await
        .expect("reopen old project");
    let reopened = handle.open_canvas(&path).await.expect("reopen canvas");
    assert_ne!(reopened.id(), &canvas);
    assert_eq!(reopened.document().viewport().x(), 70.0);
    let text = reopened
        .document()
        .node(&node_id())
        .expect("legacy node ID");
    let edge = &reopened.document().edges()[0];
    assert_eq!(edge.source_handle(), Some("text"));
    assert_eq!(edge.target_handle(), Some("input"));
    assert_eq!(text.fields()["data"]["textPath"], "assets/text./content.md");
    assert_eq!(text.fields()["data"]["nestedUnknown"]["a"]["b"][2], 1.5);

    let lock_directory = directories::lock_directory(&directories::DirectoryEnvironment::current())
        .expect("lock directory");
    let active = exercise_conflicts(
        &mut app,
        &handle,
        reopened.id(),
        &path,
        &canvas_path,
        &lock_directory,
    )
    .await;
    handle
        .open_project(ProjectLocation::new(other.clone()))
        .await
        .expect("switch after resolving conflict");
    let second = handle
        .open_canvas(&path)
        .await
        .expect("canvas in second project");
    assert_ne!(second.id(), &active);
    assert!(handle.apply_canvas(&active, viewport(900.0)).await.is_err());
    assert_eq!(
        fs::read(other.join("Canvas.json")).expect("other canvas bytes"),
        CANVAS
    );
    let (before, mut lagging) = handle.subscribe();
    for index in 0..512 {
        handle
            .apply_canvas(second.id(), viewport(f64::from(index)))
            .await
            .expect("edit while subscriber is paused");
    }
    assert!(matches!(
        lagging.next().await,
        Some(AppEventDelivery::ResyncRequired)
    ));
    assert!(lagging.next().await.is_none());
    let (resynced, _) = handle.subscribe();
    assert!(resynced.sequence() > before.sequence());
    assert!(
        resynced
            .canvases()
            .iter()
            .any(|state| state.canvas() == second.id() && state.is_modified())
    );

    handle
        .save_canvas(second.id(), None)
        .await
        .expect("save before watcher test");
    let (_, mut events) = handle.subscribe();
    let moved = other.with_file_name("second-moved");
    fs::rename(&other, &moved).expect("move watched project");
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(delivery) = events.next().await {
            if let AppEventDelivery::Event {
                event: AppEvent::CapabilityUnavailable(error),
                ..
            } = delivery
                && error.code().as_str() == "app.workspace_watcher_unavailable"
            {
                return;
            }
        }
        panic!("subscription ended before watcher degradation");
    })
    .await
    .expect("watcher degradation reported");
    let (snapshot, _) = handle.subscribe();
    assert!(
        snapshot
            .unavailable_capabilities()
            .iter()
            .any(|error| error.code().as_str() == "app.workspace_watcher_unavailable")
    );
    fs::rename(&moved, &other).expect("restore watched project");

    app.shutdown()
        .await
        .expect("shutdown after conflict resolution");
}

async fn exercise_autosave(handle: &AppHandle, canvas: &CanvasId, canvas_path: &Path) {
    tokio::time::pause();
    handle
        .apply_canvas(
            canvas,
            CanvasCommand::MoveNodes {
                moves: vec![(node_id(), Point::new(700.0, 80.0).expect("position"))],
            },
        )
        .await
        .expect("move");
    assert!(
        handle
            .canvas_view(canvas)
            .expect("view before undo")
            .can_undo()
    );
    assert!(handle.undo(canvas).await.expect("undo").is_some());
    assert_eq!(
        handle
            .canvas_view(canvas)
            .expect("view after undo")
            .document()
            .node(&node_id())
            .expect("node")
            .position()
            .expect("position")
            .x(),
        34.0
    );
    assert!(handle.redo(canvas).await.expect("redo").is_some());
    assert!(
        handle
            .undo(canvas)
            .await
            .expect("restore position")
            .is_some()
    );
    tokio::time::advance(Duration::from_millis(499)).await;
    assert_eq!(fs::read(canvas_path).expect("before autosave"), CANVAS);

    handle
        .apply_canvas(canvas, viewport(70.0))
        .await
        .expect("new edit");
    tokio::time::advance(Duration::from_millis(499)).await;
    assert_eq!(fs::read(canvas_path).expect("trailing debounce"), CANVAS);
    tokio::time::advance(Duration::from_millis(1)).await;
    tokio::time::resume();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let (snapshot, _) = handle.subscribe();
            if snapshot
                .canvases()
                .iter()
                .any(|state| state.canvas() == canvas && !state.is_modified())
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("autosave publishes");
    assert_eq!(disk_viewport(canvas_path), 70.0);
}

async fn exercise_conflicts(
    app: &mut App,
    handle: &AppHandle,
    canvas: &CanvasId,
    path: &WorkspacePath,
    canvas_path: &Path,
    lock_directory: &Path,
) -> CanvasId {
    let (snapshot, mut events) = handle.subscribe();
    fs::write(canvas_path, external_content(150.0)).expect("external edit while clean");
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(delivery) = events.next().await {
            if let AppEventDelivery::Event {
                sequence,
                event:
                    AppEvent::ExternalChange {
                        path: changed_path,
                        change: Some(ExternalFileChange::Modified { .. }),
                    },
            } = delivery
            {
                assert_eq!(&changed_path, path);
                assert!(sequence > snapshot.sequence());
                return;
            }
        }
        panic!("subscription ended before the external modification");
    })
    .await
    .expect("watcher reports external modification");

    handle
        .apply_canvas(canvas, viewport(80.0))
        .await
        .expect("local edit");
    fs::write(canvas_path, external_content(200.0)).expect("external edit");
    let error = handle
        .save_canvas(canvas, None)
        .await
        .expect_err("reject external modification");
    assert_eq!(error.code().as_str(), "app.conflict");
    let observed = observed_revision(handle, canvas);
    assert!(
        handle.close_project().await.is_err(),
        "close must retain unsaved edits"
    );
    assert!(
        app.shutdown().await.is_err(),
        "shutdown must retain unsaved edits"
    );
    let root = WorkspaceRoot::open(canvas_path.parent().expect("project directory"))
        .await
        .expect("project root");
    assert!(matches!(
        root.try_lock_editing(lock_directory).await,
        Err(WorkspaceError::ProjectInUse)
    ));
    assert_eq!(disk_viewport(canvas_path), 200.0);
    assert_eq!(
        handle
            .canvas_view(canvas)
            .expect("retained draft")
            .document()
            .viewport()
            .x(),
        80.0
    );

    let copy = WorkspacePath::parse("Copy.json").expect("copy path");
    handle
        .save_canvas(canvas, Some(SaveResolution::SaveCopy(copy.clone())))
        .await
        .expect("save draft as an independent canvas");
    assert_eq!(
        disk_viewport(&canvas_path.with_file_name("Copy.json")),
        80.0
    );
    assert!(
        handle
            .save_canvas(canvas, Some(SaveResolution::SaveCopy(copy)))
            .await
            .is_err(),
        "save copy must not overwrite an existing file"
    );
    let (snapshot, _) = handle.subscribe();
    assert!(
        snapshot
            .canvases()
            .iter()
            .any(|state| state.canvas() == canvas && state.is_modified())
    );

    fs::write(canvas_path, external_content(300.0)).expect("second external edit");
    assert!(
        handle
            .save_canvas(
                canvas,
                Some(SaveResolution::Overwrite {
                    observed_revision: Some(observed)
                })
            )
            .await
            .is_err(),
        "stale overwrite confirmation must fail"
    );
    assert_eq!(disk_viewport(canvas_path), 300.0);

    let confirmed = handle
        .canvas_view(canvas)
        .expect("revision to confirm")
        .edit_revision();
    handle
        .apply_canvas(canvas, viewport(81.0))
        .await
        .expect("new unconfirmed edit");
    assert!(
        handle
            .save_canvas(
                canvas,
                Some(SaveResolution::Reload {
                    edit_revision: confirmed
                })
            )
            .await
            .is_err(),
        "stale reload confirmation must keep later edits"
    );
    let current = handle.canvas_view(canvas).expect("later edit");
    assert_eq!(current.document().viewport().x(), 81.0);
    handle
        .save_canvas(
            canvas,
            Some(SaveResolution::Reload {
                edit_revision: current.edit_revision(),
            }),
        )
        .await
        .expect("reload with current confirmation");
    let reloaded = handle
        .open_canvas(path)
        .await
        .expect("read reloaded canvas");
    assert_ne!(reloaded.id(), canvas);
    assert_eq!(reloaded.document().viewport().x(), 300.0);
    assert!(handle.canvas_view(canvas).is_err());

    let removed_path = canvas_path.with_extension("moved");
    fs::rename(canvas_path, &removed_path).expect("move original out of the way");
    handle
        .apply_canvas(reloaded.id(), viewport(400.0))
        .await
        .expect("edit after removal");
    assert!(handle.save_canvas(reloaded.id(), None).await.is_err());
    handle
        .save_canvas(
            reloaded.id(),
            Some(SaveResolution::Overwrite {
                observed_revision: None,
            }),
        )
        .await
        .expect("confirmed recreation");
    assert_eq!(disk_viewport(canvas_path), 400.0);
    assert_eq!(disk_viewport(&removed_path), 300.0);

    handle
        .apply_canvas(reloaded.id(), viewport(500.0))
        .await
        .expect("edit recreated canvas");
    fs::write(canvas_path, external_content(600.0)).expect("third external edit");
    assert!(handle.save_canvas(reloaded.id(), None).await.is_err());
    let observed = observed_revision(handle, reloaded.id());
    handle
        .save_canvas(
            reloaded.id(),
            Some(SaveResolution::Overwrite {
                observed_revision: Some(observed),
            }),
        )
        .await
        .expect("overwrite the confirmed disk revision");
    assert_eq!(disk_viewport(canvas_path), 500.0);
    *reloaded.id()
}

fn directory(home: &Path, name: &str) -> PathBuf {
    let path = home.join(name);
    fs::create_dir(&path).expect("fixture directory");
    path
}

fn case_insensitive_alias(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let toggled: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_lowercase() {
                character.to_ascii_uppercase()
            } else {
                character.to_ascii_lowercase()
            }
        })
        .collect();
    toggled != name && path.with_file_name(toggled).exists()
}

fn node_id() -> NodeId {
    NodeId::parse("text.").expect("legacy node ID")
}

fn viewport(x: f64) -> CanvasCommand {
    CanvasCommand::SetViewport {
        viewport: Viewport::new(x, 0.0, 1.0).expect("valid viewport"),
    }
}

fn external_content(x: f64) -> Vec<u8> {
    let mut session = CanvasSession::open(CanvasDocument::parse(CANVAS).expect("old canvas"));
    session.apply(viewport(x)).expect("external viewport edit");
    session
        .document()
        .to_bytes()
        .expect("external canvas bytes")
}

fn disk_viewport(path: &Path) -> f64 {
    let bytes = fs::read(path).expect("canvas on disk");
    CanvasDocument::parse(&bytes)
        .expect("canvas parses")
        .viewport()
        .x()
}

fn observed_revision(handle: &AppHandle, canvas: &CanvasId) -> FileRevision {
    let (snapshot, _) = handle.subscribe();
    let state = snapshot
        .canvases()
        .iter()
        .find(|state| state.canvas() == canvas)
        .expect("canvas save state");
    match state.external_change() {
        Some(ExternalFileChange::Modified { revision, .. }) => revision.clone(),
        other => panic!("expected observed external modification, found {other:?}"),
    }
}
