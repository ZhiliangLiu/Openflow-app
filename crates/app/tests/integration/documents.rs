use crate::common;

use app::SaveResolution;
use types::CancellationToken;
use workspace::JournalFault;
use workspace::ProjectChange;
use workspace::ProjectWriteBatch;
use workspace::Workspace;
use workspace::WorkspaceRoot;

#[tokio::test]
async fn documents_round_trip_encodings_and_conflicts() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "project").await;

    let utf8 = project.join("note.md");
    std::fs::write(&utf8, b"hello world").expect("write");
    let view = handle
        .open_document(&common::path("note.md"))
        .await
        .expect("open");
    assert_eq!(view.text().as_ref(), "hello world");
    let same = handle
        .open_document(&common::path("note.md"))
        .await
        .expect("reopen");
    assert_eq!(view.id(), same.id());
    let saved = handle
        .save_document(view.id(), "hello openflow".to_owned(), None)
        .await
        .expect("save");
    assert_eq!(saved.text().as_ref(), "hello openflow");
    assert!(
        handle
            .document_save_state(view.id())
            .expect("save state")
            .saved_at()
            .is_some()
    );
    assert_eq!(
        std::fs::read(&utf8).expect("read"),
        b"hello openflow".to_vec()
    );

    let bom = b"\xEF\xBB\xBFbom text";
    std::fs::write(project.join("bom.txt"), bom).expect("write bom");
    let view = handle
        .open_document(&common::path("bom.txt"))
        .await
        .expect("open bom");
    assert_eq!(view.encoding(), app::TextEncoding::Utf8Bom);
    assert_eq!(view.text().as_ref(), "bom text");
    handle
        .save_document(view.id(), "bom changed".to_owned(), None)
        .await
        .expect("save bom");
    assert_eq!(
        std::fs::read(project.join("bom.txt")).expect("read bom"),
        b"\xEF\xBB\xBFbom changed".to_vec()
    );

    let mut utf16 = vec![0xFF, 0xFE];
    for unit in "utf16 \u{1F600}".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(project.join("utf16le.txt"), &utf16).expect("write utf16");
    let view = handle
        .open_document(&common::path("utf16le.txt"))
        .await
        .expect("open utf16");
    assert_eq!(view.encoding(), app::TextEncoding::Utf16Le);
    assert_eq!(view.text().as_ref(), "utf16 \u{1F600}");
    handle
        .save_document(view.id(), "utf16 \u{1F601}".to_owned(), None)
        .await
        .expect("save utf16");
    let expected = {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "utf16 \u{1F601}".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    };
    assert_eq!(
        std::fs::read(project.join("utf16le.txt")).expect("read utf16"),
        expected
    );

    std::fs::write(project.join("binary.txt"), b"bad\0file").expect("write binary");
    let error = handle
        .open_document(&common::path("binary.txt"))
        .await
        .expect_err("binary rejected");
    assert_eq!(error.code().as_str(), "app.unsupported_text_encoding");

    let conflict = project.join("conflict.txt");
    std::fs::write(&conflict, b"before").expect("write conflict");
    let view = handle
        .open_document(&common::path("conflict.txt"))
        .await
        .expect("open conflict");
    std::fs::write(&conflict, b"outside").expect("external write");
    let error = handle
        .save_document(view.id(), "after".to_owned(), None)
        .await
        .expect_err("conflict");
    assert_eq!(error.code().as_str(), "app.conflict");
    let reload = handle
        .save_document(
            view.id(),
            String::new(),
            Some(SaveResolution::Reload { edit_revision: 0 }),
        )
        .await
        .expect("reload");
    assert_ne!(reload.id(), view.id());
    assert_eq!(reload.text().as_ref(), "outside");
    assert!(handle.document_view(view.id()).is_err());
    handle.close_document(reload.id()).await.expect("close");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn saving_a_document_waits_for_journal_recovery() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "journal").await;

    let note = project.join("note.md");
    std::fs::write(&note, b"before").expect("write");
    let view = handle
        .open_document(&common::path("note.md"))
        .await
        .expect("open");

    let root = WorkspaceRoot::open(&project).await.expect("root");
    let failing = Workspace::new(root).with_journal_fault(JournalFault::Apply { change: 1 });
    let batch = ProjectWriteBatch::new()
        .with(ProjectChange::create(
            common::path("docs/pending-a.md"),
            b"first".to_vec(),
        ))
        .with(ProjectChange::create(
            common::path("docs/pending-b.md"),
            b"second".to_vec(),
        ));
    let error = failing
        .publish_batch(batch, &CancellationToken::new())
        .await
        .expect_err("injected crash");
    assert_eq!(error.code().as_str(), "workspace.recovery_required");

    let error = handle
        .save_document(view.id(), "after".to_owned(), None)
        .await
        .expect_err("saving waits for recovery");
    assert_eq!(error.code().as_str(), "workspace.recovery_required");
    assert_eq!(std::fs::read(&note).expect("read"), b"before".to_vec());
    assert_eq!(view.text().as_ref(), "before");
    app.shutdown().await.expect("shutdown");
}
