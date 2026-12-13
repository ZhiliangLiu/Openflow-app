use crate::common;

use app::{PersonalizationDocument, PersonalizationRevision};

#[tokio::test]
async fn personalization_documents_round_trip_and_enforce_limits() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let missing = handle
        .personalization_document(PersonalizationDocument::Agents)
        .await
        .expect("missing");
    assert!(!missing.exists());
    assert_eq!(missing.content(), "");

    let text = "中".repeat(20_000);
    let saved = handle
        .save_personalization_document(
            PersonalizationDocument::Agents,
            &PersonalizationRevision::missing(),
            text.clone(),
        )
        .await
        .expect("save agents");
    assert!(saved.exists());
    assert_eq!(saved.content().chars().count(), 20_000);
    let read = handle
        .personalization_document(PersonalizationDocument::Agents)
        .await
        .expect("read agents");
    assert_eq!(read.content(), text);

    let error = handle
        .save_personalization_document(
            PersonalizationDocument::Agents,
            read.revision(),
            format!("{text}x"),
        )
        .await
        .expect_err("too large");
    assert_eq!(error.code().as_str(), "app.document_too_large");

    let saved = handle
        .save_personalization_document(
            PersonalizationDocument::Memory,
            &PersonalizationRevision::missing(),
            "memory".to_owned(),
        )
        .await
        .expect("save memory");
    assert!(saved.exists());
    assert!(temp.path().join("data/memories/memory.md").exists());
    handle.delete_local_memory().await.expect("delete memory");
    assert!(!temp.path().join("data/memories/memory.md").exists());
    handle
        .delete_local_memory()
        .await
        .expect("idempotent delete");
    let agents = handle
        .personalization_document(PersonalizationDocument::Agents)
        .await
        .expect("agents kept");
    assert_eq!(agents.content(), text);

    std::fs::write(temp.path().join("user/AGENTS.md"), [0xC3, 0x28]).expect("bad utf8");
    let error = handle
        .personalization_document(PersonalizationDocument::Agents)
        .await
        .expect_err("invalid utf8");
    assert_eq!(error.code().as_str(), "app.invalid_utf8");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn delete_local_memory_removes_the_document_and_global_entries() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let data = temp.path().join("data");
    let entries = data.join("memories/entries");
    std::fs::create_dir_all(&entries).expect("entries");
    std::fs::write(entries.join("tone.md"), "global entry").expect("entry");
    std::fs::write(data.join("memories/memory.md"), "document").expect("document");
    std::fs::create_dir_all(temp.path().join("project/.openflow/memories"))
        .expect("project memories");
    std::fs::write(
        temp.path().join("project/.openflow/memories/hero.md"),
        "project entry",
    )
    .expect("project entry");

    handle.delete_local_memory().await.expect("delete memory");

    assert!(!data.join("memories/memory.md").exists());
    assert!(!entries.join("tone.md").exists());
    assert!(
        temp.path()
            .join("project/.openflow/memories/hero.md")
            .exists(),
        "project-scoped memory stays"
    );
    app.shutdown().await.expect("shutdown");
}
