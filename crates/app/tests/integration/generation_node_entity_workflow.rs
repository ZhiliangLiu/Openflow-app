use crate::common;

use std::path::Path;

use app::{
    AppHandle, AudioMode, SemanticNodeTarget, EntityImageSource, EntityMediaPlacement, EntityMediaTarget,
    FileRevision, GenerationKind, SaveEntityImageRequest, SemanticEntityReceipt,
    SemanticEntityRequest, SemanticGenerationNodeRequest, SymbolId,
};
use types::CancellationToken;

const MINIMAL_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
    0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
    0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
    0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
    0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn symbol(value: &str) -> SymbolId {
    SymbolId::parse(value).expect("symbol")
}

fn node_key(value: &str) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(symbol("main")),
        symbol(value),
    )
}

async fn create_entity(handle: &AppHandle, name: &str, category: &str) -> SemanticEntityReceipt {
    handle
        .create_semantic_entity(
            SemanticEntityRequest::new(name, category),
            CancellationToken::new(),
        )
        .await
        .expect("create entity")
}

async fn write_adopted_image_node(handle: &AppHandle, directory: &Path, node_xml: &str) {
    std::fs::create_dir_all(directory.join("media/outputs")).expect("outputs directory");
    std::fs::create_dir_all(directory.join("canvases/main/results")).expect("results directory");
    std::fs::create_dir_all(directory.join("canvases/main/nodes")).expect("nodes directory");
    std::fs::write(directory.join("media/outputs/look1.png"), MINIMAL_PNG).expect("output");
    std::fs::write(
        directory.join("canvases/main/results/look1.json"),
        "{\n  \"version\": 2,\n  \"node\": \"look1\",\n  \"src\": \"media/outputs/look1.png\"\n}\n",
    )
    .expect("result record");
    std::fs::write(directory.join("canvases/main/nodes/look1.xml"), node_xml).expect("node");
    handle.refresh_semantic_snapshot().await.expect("refresh");
}

fn adopted_output_source(directory: &Path) -> EntityImageSource {
    let result = std::fs::read(directory.join("canvases/main/results/look1.json")).expect("result bytes");
    EntityImageSource::adopted_output(node_key("look1"), FileRevision::from_bytes(&result))
}

async fn entity_target(
    handle: &AppHandle,
    entity: &SemanticEntityReceipt,
    placement: EntityMediaPlacement,
) -> (EntityMediaTarget, Vec<u8>) {
    let bytes = handle
        .read_project_file(entity.path())
        .await
        .expect("entity bytes");
    let target = EntityMediaTarget::new(
        entity.id().clone(),
        symbol("default"),
        FileRevision::from_bytes(&bytes),
        placement,
    );
    (target, bytes)
}

#[tokio::test]
async fn generation_nodes_of_every_kind_are_created_and_audio_requires_a_mode() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    common::create_semantic_project(&handle, &temp, "gen-node-create").await;
    let epoch = handle.project_epoch().expect("epoch");

    let missing_mode = handle
        .create_generation_node(
            SemanticGenerationNodeRequest::new(epoch.clone(), "配音", GenerationKind::Audio),
            SemanticNodeTarget::scratch("test"),
            None,
            CancellationToken::new(),
        )
        .await
        .expect_err("audio node without mode must fail");
    assert_eq!(missing_mode.code().as_str(), "project_model.invalid_schema");

    let audio = handle
        .create_generation_node(
            SemanticGenerationNodeRequest::new(epoch.clone(), "配音", GenerationKind::Audio)
                .with_audio_mode(AudioMode::Tts),
            SemanticNodeTarget::scratch("test"),
            None,
            CancellationToken::new(),
        )
        .await
        .expect("create audio node");
    let audio_xml =
        String::from_utf8(handle.read_project_file(audio.path()).await.expect("audio"))
            .expect("utf8");
    assert!(audio_xml.contains("<audio-gen"));
    assert!(audio_xml.contains("mode=\"tts\""));

    for kind in [GenerationKind::Video, GenerationKind::Text] {
        handle
            .create_generation_node(
                SemanticGenerationNodeRequest::new(epoch.clone(), "节点", kind),
                SemanticNodeTarget::scratch("test"),
                None,
                CancellationToken::new(),
            )
            .await
            .expect("create node");
    }

    let image = handle
        .create_generation_node(
            SemanticGenerationNodeRequest::new(epoch, "雨夜定妆", GenerationKind::Image)
                .with_prompt("银色短发，黑色风衣"),
            SemanticNodeTarget::scratch("test"),
            None,
            CancellationToken::new(),
        )
        .await
        .expect("create image node");
    assert!(image.path().as_str().starts_with(".openflow/scratch/test/nodes/"));
    assert!(!image.transaction().recorded_in_history());
    assert!(handle.read_project_file(image.path()).await.is_ok());
    assert!(handle.undo_project().await.expect("undo").is_none());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn generation_node_from_an_entity_prefills_its_description_without_touching_it() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    common::create_semantic_project(&handle, &temp, "gen-node-from-entity").await;
    let entity = create_entity(&handle, "林霄", "character").await;
    let before = handle
        .read_project_file(entity.path())
        .await
        .expect("before entity");

    let prompt = format!("@{{{}/default#desc}}", entity.id().as_str());
    let node = handle
        .create_generation_node(
            SemanticGenerationNodeRequest::new(
                handle.project_epoch().expect("epoch"),
                "林霄 · 定妆图",
                GenerationKind::Image,
            )
            .with_prompt(prompt.clone())
            .with_source_entity(entity.id().clone(), symbol("default")),
            SemanticNodeTarget::scratch("test"),
            None,
            CancellationToken::new(),
        )
        .await
        .expect("create node from entity");

    let node_xml = String::from_utf8(handle.read_project_file(node.path()).await.expect("node"))
        .expect("utf8");
    assert!(node_xml.contains(&prompt));
    let after = handle
        .read_project_file(entity.path())
        .await
        .expect("after entity");
    assert_eq!(before, after);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn saving_an_adopted_output_imports_a_copy_into_the_entity_and_undo_reverts_it() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "entity-save").await;
    let entity = create_entity(&handle, "林霄", "character").await;
    write_adopted_image_node(
        &handle,
        &directory,
        &format!(
            "<image-gen id=\"look1\" name=\"定妆\">\n  <params />\n  <prompt>@{{{}/default#desc}}</prompt>\n</image-gen>\n",
            entity.id().as_str()
        ),
    )
    .await;

    let source = adopted_output_source(&directory);
    let (target, entity_bytes) = entity_target(&handle, &entity, EntityMediaPlacement::Append).await;
    let receipt = handle
        .save_entity_image(
            SaveEntityImageRequest::new(handle.project_epoch().expect("epoch"), source, target),
            CancellationToken::new(),
        )
        .await
        .expect("save adopted image to entity");

    assert!(receipt.became_primary());
    assert!(receipt.media_path().as_str().starts_with("media/imports/"));
    assert_eq!(
        handle
            .read_project_file(receipt.media_path())
            .await
            .expect("imported copy"),
        MINIMAL_PNG
    );
    let updated = String::from_utf8(
        handle
            .read_project_file(entity.path())
            .await
            .expect("updated entity"),
    )
    .expect("utf8");
    assert!(updated.contains(receipt.media_path().as_str()));
    assert!(
        std::fs::read(directory.join("canvases/main/results/look1.json")).is_ok(),
        "saving must not touch the node's adopted output"
    );

    handle.undo_project().await.expect("undo entity save");
    assert!(handle.read_project_file(receipt.media_path()).await.is_err());
    assert_eq!(
        handle
            .read_project_file(entity.path())
            .await
            .expect("reverted entity"),
        entity_bytes
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn saving_an_adopted_output_rejects_a_changed_result_record() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "entity-save-conflict").await;
    let entity = create_entity(&handle, "林霄", "character").await;
    write_adopted_image_node(
        &handle,
        &directory,
        "<image-gen id=\"look1\" name=\"定妆\">\n  <params />\n  <prompt>test</prompt>\n</image-gen>\n",
    )
    .await;
    let source = adopted_output_source(&directory);
    std::fs::write(
        directory.join("canvases/main/results/look1.json"),
        "{\n  \"version\": 2,\n  \"node\": \"look1\",\n  \"src\": \"media/outputs/look1.png\"\n}\n\n",
    )
    .expect("change result without refreshing the snapshot");
    let (target, _) = entity_target(&handle, &entity, EntityMediaPlacement::Append).await;
    let error = handle
        .save_entity_image(
            SaveEntityImageRequest::new(handle.project_epoch().expect("epoch"), source, target),
            CancellationToken::new(),
        )
        .await
        .expect_err("changed result record rejects entity save");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn saving_an_adopted_image_into_a_new_variant_creates_it_in_one_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "entity-new-variant").await;
    let entity = create_entity(&handle, "林霄", "character").await;
    write_adopted_image_node(
        &handle,
        &directory,
        "<image-gen id=\"look1\" name=\"定妆\">\n  <params />\n  <prompt>test</prompt>\n</image-gen>\n",
    )
    .await;
    let source = adopted_output_source(&directory);
    let (target, entity_bytes) = entity_target(&handle, &entity, EntityMediaPlacement::Append).await;
    let target = app::EntityMediaTarget::new(
        target.entity().clone(),
        symbol("generated"),
        target.expected_entity_revision().clone(),
        EntityMediaPlacement::Append,
    )
    .with_new_variant_name("Generated variant");
    let receipt = handle
        .save_entity_image(
            SaveEntityImageRequest::new(handle.project_epoch().expect("epoch"), source, target),
            CancellationToken::new(),
        )
        .await
        .expect("save into new variant");
    assert_eq!(receipt.variant(), &symbol("generated"));
    let updated = String::from_utf8(
        handle
            .read_project_file(entity.path())
            .await
            .expect("updated entity"),
    )
    .expect("utf8");
    assert!(updated.contains("<variant id=\"generated\" name=\"Generated variant\">"));
    assert!(updated.contains(receipt.media_path().as_str()));
    handle.undo_project().await.expect("undo new variant save");
    assert_eq!(
        handle
            .read_project_file(entity.path())
            .await
            .expect("reverted entity"),
        entity_bytes
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn saving_an_image_into_a_voice_entity_is_rejected() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "voice-guard").await;
    let voice = create_entity(&handle, "旁白音色", "voice").await;
    write_adopted_image_node(
        &handle,
        &directory,
        "<image-gen id=\"look1\" name=\"定妆\">\n  <params />\n  <prompt>test</prompt>\n</image-gen>\n",
    )
    .await;

    let source = adopted_output_source(&directory);
    let (target, _) = entity_target(&handle, &voice, EntityMediaPlacement::Append).await;
    let error = handle
        .save_entity_image(
            SaveEntityImageRequest::new(handle.project_epoch().expect("epoch"), source, target),
            CancellationToken::new(),
        )
        .await
        .expect_err("voice entity must reject image save");
    assert_eq!(error.code().as_str(), "app.entity_media_incompatible_target");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn replacing_a_primary_image_the_node_reads_succeeds() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "self-read").await;
    let entity = create_entity(&handle, "林霄", "character").await;
    write_adopted_image_node(
        &handle,
        &directory,
        &format!(
            "<image-gen id=\"look1\" name=\"重绘\">\n  <params />\n  <inputs>\n    <ref role=\"reference-image\" target=\"{}/default#image\" />\n  </inputs>\n  <prompt>重绘 @{{{}/default#desc}}</prompt>\n</image-gen>\n",
            entity.id().as_str(),
            entity.id().as_str()
        ),
    )
    .await;

    let source = adopted_output_source(&directory);
    let (target, _) = entity_target(&handle, &entity, EntityMediaPlacement::SetPrimary).await;
    let receipt = handle
        .save_entity_image(
            SaveEntityImageRequest::new(
                handle.project_epoch().expect("epoch"),
                source,
                target,
            ),
            CancellationToken::new(),
        )
        .await
        .expect("self-read primary save succeeds");
    assert!(receipt.became_primary());

    app.shutdown().await.expect("shutdown");
}
