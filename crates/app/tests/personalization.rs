mod common;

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

    std::fs::write(temp.path().join("data/AGENTS.md"), [0xC3, 0x28]).expect("bad utf8");
    let error = handle
        .personalization_document(PersonalizationDocument::Agents)
        .await
        .expect_err("invalid utf8");
    assert_eq!(error.code().as_str(), "app.invalid_utf8");
    app.shutdown().await.expect("shutdown");
}
