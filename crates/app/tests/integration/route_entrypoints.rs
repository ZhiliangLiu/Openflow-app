use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use app::{
    App, AppConfig, CanvasDocumentV2, CloneProjectRequest, ConfirmationRequest, Dialogs,
    FileManager, NewSemanticProject, PlatformPorts, PortFuture, SaveTarget, UrlOpener,
    WorkspacePath,
};
use logging::LogConfig;

const CACHED_URL: &str = "https://example.com/cached.png";
const CACHED_HASH: &str = "c386b5f916061228251c198ee13542366b8d234222c94e0957f76f8380f08265";

struct FakeDialogs {
    directory: Mutex<Option<PathBuf>>,
    names: Arc<Mutex<Vec<String>>>,
}

impl Dialogs for FakeDialogs {
    fn select_directory(&self) -> PortFuture<'_, Option<PathBuf>> {
        Box::pin(async move {
            self.directory
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take()
        })
    }

    fn select_file(&self) -> PortFuture<'_, Option<PathBuf>> {
        Box::pin(async { None })
    }

    fn select_save_file(&self, file_name: String) -> PortFuture<'_, Option<SaveTarget>> {
        Box::pin(async move {
            self.names
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(file_name);
            None
        })
    }

    fn confirm(&self, _request: ConfirmationRequest) -> PortFuture<'_, bool> {
        Box::pin(async { false })
    }
}

struct FakeFileManager {
    revealed: Arc<Mutex<Vec<PathBuf>>>,
}

impl FileManager for FakeFileManager {
    fn reveal(&self, path: PathBuf) -> PortFuture<'_, Result<(), app::AppError>> {
        Box::pin(async move {
            self.revealed
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(path);
            Ok(())
        })
    }
}

struct FakeUrlOpener {
    opened: Arc<Mutex<Vec<String>>>,
}

impl UrlOpener for FakeUrlOpener {
    fn open(&self, url: String) -> PortFuture<'_, Result<(), app::AppError>> {
        Box::pin(async move {
            self.opened
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(url);
            Ok(())
        })
    }
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

#[tokio::test]
async fn master_route_entrypoints() {
    let root = tempfile::tempdir().expect("root");
    let data = root.path().join("data");
    let installation = root.path().join("installation");
    let project = root.path().join("project");
    for directory in [&data, &installation, &project] {
        fs::create_dir_all(directory).expect("directory");
    }

    let revealed = Arc::new(Mutex::new(Vec::new()));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let save_names = Arc::new(Mutex::new(Vec::new()));
    let dialogs = Arc::new(FakeDialogs {
        directory: Mutex::new(None),
        names: save_names.clone(),
    });
    let file_manager: Arc<dyn FileManager> = Arc::new(FakeFileManager {
        revealed: revealed.clone(),
    });
    let url_opener: Arc<dyn UrlOpener> = Arc::new(FakeUrlOpener {
        opened: opened.clone(),
    });
    let ports = PlatformPorts::default()
        .with_dialogs(dialogs)
        .with_file_manager(file_manager)
        .with_url_opener(url_opener);
    let app = App::start(
        AppConfig::new(
            data,
            installation,
            LogConfig::new(root.path().join("logs"), "test").with_stderr(false),
        ),
        ports,
    )
    .await
    .expect("start app");
    let handle = app.handle();
    let summary = handle
        .create_semantic_project(NewSemanticProject::new(project.clone(), "project"))
        .await
        .expect("create project");
    fs::write(project.join("notes.txt"), b"hello").expect("notes file");
    fs::create_dir_all(project.join("assets/chatImages")).expect("chat image directory");
    let mut png = vec![0u8; 33];
    png[..8].copy_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    png[12..16].copy_from_slice(b"IHDR");
    fs::write(
        project.join(format!("assets/chatImages/{CACHED_HASH}.png")),
        &png,
    )
    .expect("cached chat image");

    let entries = handle
        .list_project_entries(&path(""))
        .await
        .expect("list entries");
    assert!(
        entries
            .iter()
            .any(|entry| entry.path().as_str() == "notes.txt")
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.path().as_str() == "canvases")
    );
    assert_eq!(
        handle
            .read_project_file(&path("notes.txt"))
            .await
            .expect("read file"),
        b"hello"
    );
    assert_eq!(
        handle
            .read_project_file(&path("missing.txt"))
            .await
            .expect_err("missing file")
            .code()
            .as_str(),
        "workspace.not_found"
    );
    assert_eq!(
        handle
            .list_project_entries(&path("missing"))
            .await
            .expect_err("missing directory")
            .code()
            .as_str(),
        "workspace.not_found"
    );

    handle
        .create_project_directory(&path("folder"))
        .await
        .expect("create directory");
    handle
        .copy_project_entry(&path("notes.txt"), &path("folder/notes.txt"))
        .await
        .expect("copy entry");
    handle
        .rename_project_entry(&path("folder/notes.txt"), &path("folder/renamed.txt"))
        .await
        .expect("rename entry");
    assert_eq!(
        handle
            .read_project_file(&path("folder/renamed.txt"))
            .await
            .expect("read copy"),
        b"hello"
    );

    let source = handle
        .project_file_source(&path("notes.txt"))
        .await
        .expect("file source");
    assert_eq!(source.size(), 5);
    assert_eq!(source.mime_type(), "text/plain");
    assert!(source.absolute_path().is_file());
    assert!(source.absolute_path().starts_with(summary.directory()));
    assert_eq!(
        handle
            .project_file_revision(&path("notes.txt"))
            .await
            .expect("file revision")
            .expect("file revision present"),
        app::FileRevision::from_bytes(b"hello")
    );
    assert_eq!(
        handle
            .project_file_source(&path("folder"))
            .await
            .expect_err("directory source")
            .code()
            .as_str(),
        "workspace.unsupported_entry"
    );
    assert_eq!(
        handle
            .project_file_source(&path("missing.txt"))
            .await
            .expect_err("missing source")
            .code()
            .as_str(),
        "app.not_found"
    );

    let saved = root.path().join("saved.txt");
    handle
        .save_project_file_as(&path("notes.txt"), SaveTarget::new(saved.clone()))
        .await
        .expect("save copy");
    assert_eq!(fs::read(&saved).expect("saved bytes"), b"hello");
    assert_eq!(
        handle
            .save_project_file_as(
                &path("notes.txt"),
                SaveTarget::new(root.path().join("bad:name.txt")),
            )
            .await
            .expect_err("invalid save target")
            .code()
            .as_str(),
        "app.invalid_file_name"
    );
    assert_eq!(
        handle
            .reveal_project_entry(&path("missing.txt"))
            .await
            .expect_err("missing reveal")
            .code()
            .as_str(),
        "app.not_found"
    );
    assert!(
        handle
            .select_save_file("report.zip".to_owned())
            .await
            .expect("save dialog")
            .is_none()
    );
    assert_eq!(
        save_names
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_slice(),
        ["report.zip"]
    );
    assert_eq!(
        handle
            .select_save_file("bad:name.zip".to_owned())
            .await
            .expect_err("invalid save name")
            .code()
            .as_str(),
        "app.invalid_file_name"
    );

    let export_path = root.path().join("project.zip");
    let export = handle
        .export_project(SaveTarget::new(export_path.clone()))
        .expect("export task");
    let export = export.result().await.expect("export result");
    assert!(export.summary().entries() >= 1);
    assert!(fs::metadata(&export_path).expect("archive metadata").len() > 0);
    let invalid_export = handle
        .export_project(SaveTarget::new(root.path().join("bad:name.zip")))
        .err()
        .expect("invalid export target");
    assert_eq!(invalid_export.code().as_str(), "app.invalid_file_name");

    handle
        .reveal_project_entry(&path("notes.txt"))
        .await
        .expect("reveal entry");
    assert_eq!(
        revealed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len(),
        1
    );
    assert!(revealed.lock().unwrap_or_else(|error| error.into_inner())[0].ends_with("notes.txt"));

    handle
        .open_url("https://example.com/page")
        .await
        .expect("open url");
    assert_eq!(
        opened
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_slice(),
        ["https://example.com/page"]
    );
    assert_eq!(
        handle
            .open_url("https://user:secret@example.com/page")
            .await
            .expect_err("credentialed url")
            .code()
            .as_str(),
        "app.invalid_url"
    );

    let image = handle
        .import_chat_image(CACHED_URL)
        .await
        .expect("cached chat image");
    assert_eq!(
        image.path().as_str(),
        format!("assets/chatImages/{CACHED_HASH}.png")
    );
    assert_eq!(image.mime_type(), "image/png");
    assert_eq!(image.size(), png.len() as u64);
    assert_eq!(
        handle
            .import_chat_image("file:///etc/passwd")
            .await
            .expect_err("unsupported image url")
            .code()
            .as_str(),
        "app.invalid_url"
    );

    let cancelled = handle
        .clone_project(CloneProjectRequest::new("https://example.com/project.zip"))
        .expect("clone task")
        .result()
        .await
        .expect_err("no directory chosen");
    assert_eq!(cancelled.code().as_str(), "app.cancelled");
    assert_eq!(
        handle
            .clone_project(CloneProjectRequest::new("http://example.com/project.zip"))
            .err()
            .expect("plain http clone")
            .code()
            .as_str(),
        "app.invalid_url"
    );

    handle
        .delete_project_entry(&path("folder/renamed.txt"), false)
        .await
        .expect("delete regular file");
    assert!(!project.join("folder/renamed.txt").exists());
    assert_eq!(
        handle
            .delete_project_entry(&path("canvases/main/canvas.json"), false)
            .await
            .expect_err("cannot delete last valid canvas")
            .code()
            .as_str(),
        "app.last_canvas"
    );
    assert!(project.join("canvases/main/canvas.json").exists());

    fs::create_dir_all(project.join("canvases/second")).expect("second canvas directory");
    fs::write(
        project.join("canvases/second/canvas.json"),
        CanvasDocumentV2::new("second".to_owned(), "Second".to_owned())
            .expect("second canvas")
            .to_bytes()
            .expect("second canvas bytes"),
    )
    .expect("second canvas file");
    handle
        .delete_project_entry(&path("canvases/main/canvas.json"), false)
        .await
        .expect("delete first canvas when second exists");
    assert!(!project.join("canvases/main/canvas.json").exists());
    fs::create_dir_all(project.join("canvases/folder")).expect("folder canvas directory");
    fs::write(
        project.join("canvases/folder/canvas.json"),
        CanvasDocumentV2::new("folder".to_owned(), "Folder".to_owned())
            .expect("folder canvas")
            .to_bytes()
            .expect("folder canvas bytes"),
    )
    .expect("folder canvas file");
    fs::create_dir_all(project.join("canvases/nested")).expect("nested canvas directory");
    fs::rename(
        project.join("canvases/folder/canvas.json"),
        project.join("canvases/nested/canvas.json"),
    )
    .expect("move canvas");
    handle
        .delete_project_entry(&path("canvases/second/canvas.json"), false)
        .await
        .expect("delete the second canvas");
    assert_eq!(
        handle
            .delete_project_entry(&path("canvases/nested"), true)
            .await
            .expect_err("cannot recursively delete the last canvas")
            .code()
            .as_str(),
        "app.last_canvas"
    );
    assert!(project.join("canvases/nested/canvas.json").exists());
}
