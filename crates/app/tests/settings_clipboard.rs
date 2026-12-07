use std::fs;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use app::{
    App, AppConfig, AppError, AppEvent, AppEventDelivery, AppHandle, CanvasCommand, CanvasDocument,
    ClipboardAccess, NodeId, PlatformPorts, Point, PortFuture, ProjectLocation, SettingsPatch,
    WorkspacePath,
};
use logging::LogConfig;
use serde_json::{Value, json};

struct FakeClipboard {
    text: Mutex<Option<String>>,
}

impl FakeClipboard {
    fn new() -> Self {
        Self {
            text: Mutex::new(None),
        }
    }

    fn current(&self) -> Option<String> {
        self.text
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

impl ClipboardAccess for FakeClipboard {
    fn read_text(&self) -> PortFuture<'_, Result<Option<String>, AppError>> {
        Box::pin(async move { Ok(self.current()) })
    }

    fn write_text(&self, text: String) -> PortFuture<'_, Result<(), AppError>> {
        Box::pin(async move {
            *self.text.lock().unwrap_or_else(|error| error.into_inner()) = Some(text);
            Ok(())
        })
    }
}

struct Harness {
    handle: AppHandle,
    clipboard: Arc<FakeClipboard>,
}

static LOCK: Mutex<()> = Mutex::new(());
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static HARNESS: OnceLock<Harness> = OnceLock::new();

fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("runtime")
    })
}

fn harness() -> &'static Harness {
    HARNESS.get_or_init(|| {
        let root = tempfile::tempdir().expect("root");
        let data = root.path().join("data");
        let installation = root.path().join("installation");
        fs::create_dir_all(&data).expect("data");
        fs::create_dir_all(&installation).expect("installation");
        fs::write(
            data.join("settings.json"),
            r#"{"unknownLegacyKey":{"nested":42}}"#,
        )
        .expect("seed settings");
        let clipboard = Arc::new(FakeClipboard::new());
        let ports = PlatformPorts::default().with_clipboard(clipboard.clone());
        let config = AppConfig::new(
            data,
            installation,
            LogConfig::new(root.path().join("logs"), "test").with_stderr(false),
        )
        .with_runtime(runtime().handle().clone());
        let app = runtime()
            .block_on(App::start(config, ports))
            .expect("start app");
        let handle = app.handle();
        std::mem::forget(root);
        std::mem::forget(app);
        Harness { handle, clipboard }
    })
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

fn project_with_empty_canvas() -> tempfile::TempDir {
    let project = tempfile::tempdir().expect("project");
    fs::write(
        project.path().join("canvas.json"),
        CanvasDocument::new().to_bytes().expect("canvas bytes"),
    )
    .expect("write canvas");
    project
}

#[test]
fn logs_returns_handle_when_logging_initialized() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let harness = harness();
    assert!(harness.handle.logs().handle().is_some());
}

#[test]
fn settings_round_trip_preserves_unknown_keys_detects_conflict_and_emits_event() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let handle = harness().handle.clone();
    runtime().block_on(async {
        let initial = handle.settings().await.expect("initial settings");
        assert_eq!(
            initial.value("unknownLegacyKey"),
            Some(&json!({"nested": 42}))
        );

        let (_snapshot, mut events) = handle.subscribe();
        let patch = SettingsPatch::default()
            .with_value("theme", Value::String("dark".to_owned()))
            .with_value("language", Value::String("en".to_owned()));
        let updated = handle
            .update_settings(initial.revision().clone(), patch)
            .await
            .expect("update settings");

        assert_ne!(updated.revision(), initial.revision());
        assert_eq!(
            updated.value("theme"),
            Some(&Value::String("dark".to_owned()))
        );
        assert_eq!(
            updated.value("language"),
            Some(&Value::String("en".to_owned()))
        );
        assert_eq!(
            updated.value("unknownLegacyKey"),
            Some(&json!({"nested": 42}))
        );

        let reread = handle.settings().await.expect("reread settings");
        assert_eq!(reread.revision(), updated.revision());
        assert_eq!(
            reread.value("theme"),
            Some(&Value::String("dark".to_owned()))
        );
        assert_eq!(
            reread.value("unknownLegacyKey"),
            Some(&json!({"nested": 42}))
        );

        let received = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match events.next().await {
                    Some(AppEventDelivery::Event {
                        event: AppEvent::SettingsChanged { settings },
                        ..
                    }) => break Some(settings),
                    Some(_) => continue,
                    None => break None,
                }
            }
        })
        .await
        .expect("SettingsChanged timeout")
        .expect("SettingsChanged received");
        assert_eq!(received.revision(), updated.revision());
        assert_eq!(
            received.value("theme"),
            Some(&Value::String("dark".to_owned()))
        );

        let stale_patch =
            SettingsPatch::default().with_value("theme", Value::String("light".to_owned()));
        let conflict = handle
            .update_settings(initial.revision().clone(), stale_patch)
            .await
            .expect_err("stale revision must conflict");
        assert_eq!(conflict.code().as_str(), "app.conflict");

        let after_conflict = handle.settings().await.expect("settings after conflict");
        assert_eq!(after_conflict.revision(), updated.revision());
        assert_eq!(
            after_conflict.value("theme"),
            Some(&Value::String("dark".to_owned()))
        );
    });
}

#[test]
fn clipboard_copy_paste_undo_expired_and_cross_project_rules() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let harness = harness();
    let handle = harness.handle.clone();
    let clipboard = harness.clipboard.clone();

    runtime().block_on(async {
        let project_a = project_with_empty_canvas();
        let project_b = project_with_empty_canvas();
        fs::write(project_a.path().join("body.md"), "embedded body").expect("write body");

        handle
            .open_project(ProjectLocation::new(project_a.path().to_path_buf()))
            .await
            .expect("open project A");
        let canvas_a = handle
            .open_canvas(&path("canvas.json"))
            .await
            .expect("open canvas A");
        let canvas_a_id = *canvas_a.id();

        let plain_id = NodeId::parse("plain-node").expect("plain id");
        handle
            .apply_canvas(
                &canvas_a_id,
                CanvasCommand::AddNode {
                    id: Some(plain_id.clone()),
                    node_type: "textNode".to_owned(),
                    position: Point::new(10.0, 20.0).expect("point"),
                    data: json!({"label": "Plain", "textPath": "body.md"}),
                    parent: None,
                },
            )
            .await
            .expect("add plain node");

        let ref_id = NodeId::parse("ref-node").expect("ref id");
        handle
            .apply_canvas(
                &canvas_a_id,
                CanvasCommand::AddNode {
                    id: Some(ref_id.clone()),
                    node_type: "imageNode".to_owned(),
                    position: Point::new(40.0, 50.0).expect("point"),
                    data: json!({
                        "label": "Image",
                        "outputs": {
                            "image": {
                                "dataType": "IMAGE",
                                "value": {
                                    "url": "assets/ref-node/pic.png",
                                    "mimeType": "image/png"
                                }
                            }
                        }
                    }),
                    parent: None,
                },
            )
            .await
            .expect("add ref node");

        handle
            .copy_canvas_nodes(&canvas_a_id, std::slice::from_ref(&plain_id))
            .await
            .expect("copy plain node");
        let token_plain = clipboard.current().expect("clipboard token written");
        assert!(token_plain.starts_with("openflow:paste-node:"));

        let revision_before = handle
            .canvas_view(&canvas_a_id)
            .expect("view")
            .edit_revision();
        let wrong_token_error = handle
            .paste_canvas_nodes(
                &canvas_a_id,
                "openflow:paste-node:expired",
                Point::new(100.0, 200.0).expect("point"),
            )
            .await
            .expect_err("wrong token must fail");
        assert_eq!(wrong_token_error.code().as_str(), "app.clipboard_expired");
        assert_eq!(
            handle
                .canvas_view(&canvas_a_id)
                .expect("view")
                .edit_revision(),
            revision_before
        );

        let pasted = handle
            .paste_canvas_nodes(
                &canvas_a_id,
                &token_plain,
                Point::new(100.0, 200.0).expect("point"),
            )
            .await
            .expect("paste plain node");
        assert_eq!(pasted.added().len(), 1);
        let pasted_id = pasted.added()[0].clone();
        let view_after_paste = handle.canvas_view(&canvas_a_id).expect("view after paste");
        let pasted_node = view_after_paste
            .document()
            .node(&pasted_id)
            .expect("pasted node present");
        let pasted_position = pasted_node.position().expect("pasted position");
        assert_eq!(pasted_position.x(), 100.0);
        assert_eq!(pasted_position.y(), 200.0);

        let undone = handle
            .undo(&canvas_a_id)
            .await
            .expect("undo paste")
            .expect("undo produced change");
        assert_eq!(undone.removed(), std::slice::from_ref(&pasted_id));
        assert!(
            handle
                .canvas_view(&canvas_a_id)
                .expect("view after undo")
                .document()
                .node(&pasted_id)
                .is_none()
        );

        handle
            .open_project(ProjectLocation::new(project_b.path().to_path_buf()))
            .await
            .expect("open project B");
        let canvas_b = handle
            .open_canvas(&path("canvas.json"))
            .await
            .expect("open canvas B");
        let canvas_b_id = *canvas_b.id();

        let cross_ok = handle
            .paste_canvas_nodes(
                &canvas_b_id,
                &token_plain,
                Point::new(300.0, 400.0).expect("point"),
            )
            .await
            .expect("cross-project paste without file reference must succeed");
        assert_eq!(cross_ok.added().len(), 1);
        let cross_pasted_id = &cross_ok.added()[0];
        let cross_view = handle.canvas_view(&canvas_b_id).expect("cross view");
        let cross_node = cross_view
            .document()
            .node(cross_pasted_id)
            .expect("cross node");
        assert_eq!(
            cross_node.data().and_then(|data| data.get("textSnapshot")),
            Some(&Value::String("embedded body".to_owned()))
        );
        assert!(
            cross_node
                .data()
                .and_then(|data| data.get("textPath"))
                .is_none()
        );

        handle
            .open_project(ProjectLocation::new(project_a.path().to_path_buf()))
            .await
            .expect("reopen project A");
        let canvas_a_reopened = handle
            .open_canvas(&path("canvas.json"))
            .await
            .expect("reopen canvas A");
        let canvas_a_reopened_id = *canvas_a_reopened.id();
        handle
            .copy_canvas_nodes(&canvas_a_reopened_id, std::slice::from_ref(&ref_id))
            .await
            .expect("copy ref node");
        let token_ref = clipboard.current().expect("ref token");
        assert_ne!(token_ref, token_plain);

        let expired_old = handle
            .paste_canvas_nodes(
                &canvas_a_reopened_id,
                &token_plain,
                Point::new(10.0, 10.0).expect("point"),
            )
            .await
            .expect_err("previous token must expire after new copy");
        assert_eq!(expired_old.code().as_str(), "app.clipboard_expired");

        handle
            .open_project(ProjectLocation::new(project_b.path().to_path_buf()))
            .await
            .expect("reopen project B");
        let canvas_b_reopened = handle
            .open_canvas(&path("canvas.json"))
            .await
            .expect("reopen canvas B");
        let canvas_b_reopened_id = *canvas_b_reopened.id();
        let revision_b_before = handle
            .canvas_view(&canvas_b_reopened_id)
            .expect("view B")
            .edit_revision();
        let mismatch = handle
            .paste_canvas_nodes(
                &canvas_b_reopened_id,
                &token_ref,
                Point::new(50.0, 60.0).expect("point"),
            )
            .await
            .expect_err("cross-project paste with workspace file reference must fail");
        assert_eq!(mismatch.code().as_str(), "app.clipboard_project_mismatch");
        assert_eq!(
            handle
                .canvas_view(&canvas_b_reopened_id)
                .expect("view B after mismatch")
                .edit_revision(),
            revision_b_before
        );

        handle.close_project().await.expect("close project B");
    });
}
