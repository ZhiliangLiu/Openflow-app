mod common;

use std::fs::read_dir;
use std::path::Path;

use app::{CreativeDefaults, NewSemanticProject};
use tempfile::TempDir;

fn file_names(directory: &Path) -> Vec<String> {
    read_dir(directory)
        .expect("read directory")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn write_png(path: &Path) -> Vec<u8> {
    let bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];
    std::fs::write(path, &bytes).expect("write png");
    bytes
}

#[tokio::test]
async fn semantic_sessions_use_openflow_sessions_and_revision_checks() {
    let temp = TempDir::new().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("semantic-sessions");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "Semantic Sessions")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let first = handle
        .open_agent_session(None)
        .await
        .expect("first session");
    let second = handle
        .open_agent_session(None)
        .await
        .expect("second session");
    let session_root = directory.join(".openflow/sessions");
    let names = file_names(&session_root);
    assert!(names.contains(&first.file().as_str().to_owned()));
    assert!(names.contains(&second.file().as_str().to_owned()));
    assert!(!directory.join(".agent/sessions").exists());

    let stored = std::fs::read(session_root.join(first.file().as_str())).expect("session bytes");
    assert!(!stored.is_empty());

    let sessions = handle.list_agent_sessions().await.expect("list sessions");
    assert_eq!(sessions.len(), 2);
    let remaining = session_root.join(second.file().as_str());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&remaining)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_attachments_are_content_addressed_and_reused() {
    let temp = TempDir::new().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("semantic-attachments");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "Semantic Attachments")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let source = temp.path().join("frame.png");
    let bytes = write_png(&source);
    let first = handle
        .import_attachment(source.clone())
        .await
        .expect("import attachment");
    let second = handle
        .import_attachment(source)
        .await
        .expect("reuse attachment");
    assert_eq!(first.path(), second.path());
    assert!(first.path().starts_with(".openflow/attachments/"));
    assert!(first.path().ends_with(".png"));
    let stored = std::fs::read(directory.join(first.path())).expect("stored attachment");
    assert_eq!(stored, bytes);
    let names = file_names(&directory.join(".openflow/attachments"));
    assert_eq!(names.len(), 1);
    assert!(!directory.join(".agent/attachments").exists());
    assert!(!directory.join("assets/chat").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(directory.join(first.path()))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn legacy_projects_keep_agent_session_and_attachment_roots() {
    let temp = TempDir::new().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_project(&handle, &temp, "legacy-runtime").await;
    let session = handle.open_agent_session(None).await.expect("session");
    let session_root = directory.join(".agent/sessions");
    assert!(file_names(&session_root).contains(&session.file().as_str().to_owned()));
    assert!(!directory.join(".openflow/sessions").exists());
    let source = temp.path().join("frame.png");
    write_png(&source);
    let attachment = handle
        .import_attachment(source)
        .await
        .expect("import attachment");
    assert!(attachment.path().starts_with(".agent/attachments/"));
    assert!(!directory.join(".openflow/attachments").exists());
    assert!(directory.join(attachment.path()).exists());
    app.shutdown().await.expect("shutdown");
}
