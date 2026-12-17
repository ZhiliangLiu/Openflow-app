use std::fs;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use app::{
    App, AppConfig, AppError, AppEvent, AppEventDelivery, AppHandle, CanvasNode, CanvasNodeData,
    ClipboardAccess, NewSemanticProject, NodeId, NodeLayout, NoteContent, PlatformPorts, Point,
    PortFuture, ProjectLocation, SemanticCanvasEdit, SemanticCanvasPaste, SemanticEntityRequest,
    SemanticMediaImport, SemanticMediaMount, SettingsPatch, ViewPatch, WorkspacePath,
};
use logging::LogConfig;
use serde_json::{Value, json};
use types::CancellationToken;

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

fn common_path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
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
fn semantic_clipboard_copy_paste_undo_expired_and_cross_project_rules() {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let harness = harness();
    let handle = harness.handle.clone();
    let clipboard = harness.clipboard.clone();

    runtime().block_on(async {
        let project_a = tempfile::tempdir().expect("project A");
        let project_b = tempfile::tempdir().expect("project B");
        handle
            .create_semantic_project(NewSemanticProject::new(
                project_a.path().to_path_buf(),
                "Clipboard A",
            ))
            .await
            .expect("create project A");
        handle
            .create_semantic_entity(
                SemanticEntityRequest::new("林霄", "character"),
                CancellationToken::new(),
            )
            .await
            .expect("create entity");
        handle
            .write_project_file(
                &common_path("canvases/main/nodes/shot.xml"),
                "<image-gen id=\"shot\" name=\"Shot\">\n  <params model=\"image-preview\" provider=\"studio\" />\n  <prompt>@{linxiao}</prompt>\n</image-gen>\n",
                None,
            )
            .await
            .expect("write generation node");
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let media_source = project_a.path().join("source.png");
        std::fs::write(&media_source, b"png-bytes").expect("media source");
        let media = handle
            .import_semantic_media(
                SemanticMediaImport::new(media_source),
                CancellationToken::new(),
            )
            .await
            .expect("import media");

        let canvas = common_path("canvases/main/canvas.json");
        let view = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("open canvas A");
        let note_id = NodeId::parse("plain-node").expect("note id");
        let card_id = NodeId::parse("shot").expect("card id");
        let note = CanvasNode::new(
            note_id.clone(),
            CanvasNodeData::Note(NoteContent::new("embedded body".to_owned())),
            Point::new(10.0, 20.0).expect("point"),
        );
        handle
            .apply_semantic_canvas_edit(
                SemanticCanvasEdit::new(canvas.clone())
                    .expected_revision(view.revision().clone())
                    .with_patch(ViewPatch::AddNode {
                        index: 0,
                        node: note,
                    })
                    .with_patch(ViewPatch::SetLayout {
                        layout: NodeLayout::new(card_id.clone(), Point::new(40.0, 50.0).expect("point")),
                    }),
                CancellationToken::new(),
            )
            .await
            .expect("add nodes");
        let view = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("reopen canvas A");
        let media_node = handle
            .mount_semantic_media(
                SemanticMediaMount::new(
                    canvas.clone(),
                    view.revision().clone(),
                    media.path().clone(),
                    Point::new(70.0, 80.0).expect("point"),
                ),
                CancellationToken::new(),
            )
            .await
            .expect("mount media");
        let media_node_id = media_node
            .node_ids()
            .first()
            .expect("mounted media node")
            .clone();

        let copied = handle
            .copy_semantic_canvas_nodes(&canvas, std::slice::from_ref(&note_id))
            .await
            .expect("copy note");
        assert_eq!(clipboard.current().as_deref(), Some(copied.token()));
        let view = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("reopen canvas A");
        let pasted = handle
            .paste_semantic_canvas_nodes(
                SemanticCanvasPaste::new(
                    canvas.clone(),
                    view.revision().clone(),
                    copied.token(),
                    Point::new(100.0, 200.0).expect("point"),
                ),
                CancellationToken::new(),
            )
            .await
            .expect("paste note");
        assert_eq!(pasted.node_ids().len(), 1);
        let pasted_id = pasted.node_ids()[0].clone();
        let view = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("view after paste");
        let pasted_node = view.document().node(&pasted_id).expect("pasted node");
        assert_eq!(pasted_node.position().x(), 100.0);
        assert_eq!(pasted_node.position().y(), 200.0);

        handle.undo_project().await.expect("undo paste");
        let view = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("view after undo");
        assert!(view.document().node(&pasted_id).is_none());

        let bad_token = handle
            .paste_semantic_canvas_nodes(
                SemanticCanvasPaste::new(
                    canvas.clone(),
                    view.revision().clone(),
                    "openflow:paste-node:expired",
                    Point::new(0.0, 0.0).expect("point"),
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("unknown token");
        assert_eq!(bad_token.code().as_str(), "app.clipboard_expired");

        handle
            .copy_semantic_canvas_nodes(&canvas, std::slice::from_ref(&card_id))
            .await
            .expect("copy generation node card");
        let reference_token = clipboard.current().expect("generation node token");
        assert_ne!(reference_token, copied.token());

        handle
            .create_semantic_project(NewSemanticProject::new(
                project_b.path().to_path_buf(),
                "Clipboard B",
            ))
            .await
            .expect("create project B");
        let view_b = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("open canvas B");
        let mismatch = handle
            .paste_semantic_canvas_nodes(
                SemanticCanvasPaste::new(
                    canvas.clone(),
                    view_b.revision().clone(),
                    &reference_token,
                    Point::new(10.0, 10.0).expect("point"),
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("cross-project reference is refused");
        assert_eq!(mismatch.code().as_str(), "app.clipboard_project_mismatch");

        handle
            .open_project(ProjectLocation::new(project_a.path().to_path_buf()))
            .await
            .expect("reopen project A");
        handle
            .copy_semantic_canvas_nodes(&canvas, std::slice::from_ref(&note_id))
            .await
            .expect("copy note again");
        let note_token = clipboard.current().expect("note token");
        handle
            .open_project(ProjectLocation::new(project_b.path().to_path_buf()))
            .await
            .expect("reopen project B");
        let view_b = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("open canvas B");
        let cross_note = handle
            .paste_semantic_canvas_nodes(
                SemanticCanvasPaste::new(
                    canvas.clone(),
                    view_b.revision().clone(),
                    &note_token,
                    Point::new(300.0, 400.0).expect("point"),
                ),
                CancellationToken::new(),
            )
            .await
            .expect("cross-project note paste");
        let cross_view = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("cross view");
        let cross_node = cross_view
            .document()
            .node(&cross_note.node_ids()[0])
            .expect("cross note");
        assert_eq!(
            cross_node.data(),
            &CanvasNodeData::Note(NoteContent::new("embedded body".to_owned()))
        );

        handle
            .open_project(ProjectLocation::new(project_a.path().to_path_buf()))
            .await
            .expect("reopen project A");
        handle
            .copy_semantic_canvas_nodes(&canvas, std::slice::from_ref(&media_node_id))
            .await
            .expect("copy media");
        let media_token = clipboard.current().expect("media token");
        handle
            .open_project(ProjectLocation::new(project_b.path().to_path_buf()))
            .await
            .expect("reopen project B again");
        let view_b = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("open canvas B again");
        let cross_media = handle
            .paste_semantic_canvas_nodes(
                SemanticCanvasPaste::new(
                    canvas.clone(),
                    view_b.revision().clone(),
                    &media_token,
                    Point::new(500.0, 600.0).expect("point"),
                ),
                CancellationToken::new(),
            )
            .await
            .expect("cross-project media paste");
        let cross_view = handle
            .open_semantic_canvas(&canvas)
            .await
            .expect("cross media view");
        let media = cross_view
            .document()
            .node(&cross_media.node_ids()[0])
            .expect("cross media node");
        let CanvasNodeData::Media(media) = media.data() else {
            panic!("cross-project media node");
        };
        assert!(media.src().starts_with("media/imports/"));
        assert!(project_b.path().join(media.src()).is_file());

        handle.close_project().await.expect("close project B");
    });
}
