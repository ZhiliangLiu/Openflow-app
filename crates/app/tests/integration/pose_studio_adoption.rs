use crate::common;

#[cfg(feature = "test-support")]
use std::sync::Arc;

use app::{
    AppHandle, CreativeDefaults, NewSemanticProject, PoseAdoptionRequest, ProjectPatch,
    ProjectTransaction, SemanticInputBindingRequest, SymbolId, WorkspacePath,
};
#[cfg(feature = "test-support")]
use app::{PlatformPorts, PoseExportGate, ProjectLocation, test_support::ScriptedMediaProvider};
#[cfg(feature = "test-support")]
use providers::{
    InputRoleSpec, MediaType, ModelParameterSchema, ProviderDescriptor, ProviderModel,
    ProviderModelType, ReferenceRole,
};
use scene::{
    ContactPin, ContactPinTarget, JointDragTarget, OrbitCamera, PoseScene, PoseStudioDocument,
    PreviewFrame, PreviewSize, SkeletonJoint, Vec3, encode_frame_png, rest_joint_positions,
};
use types::CancellationToken;

const FIRST_CHARACTER_XML: &str = r#"<entity id="linxiao" kind="character" name="Lin Xiao">
  <variant id="default" name="Default">
    <desc>Lin Xiao portrait.</desc>
    <media id="primary" src="media/imports/linxiao.png" name="Portrait" />
  </variant>
</entity>
"#;

const SECOND_CHARACTER_XML: &str = r#"<entity id="suqing" kind="character" name="Su Qing">
  <variant id="default" name="Default">
    <desc>Su Qing portrait.</desc>
    <media id="primary" src="media/imports/suqing.png" name="Portrait" />
  </variant>
</entity>
"#;

const BACKDROP_XML: &str = r#"<entity id="backdrop" kind="location" name="Backdrop">
  <variant id="default" name="Default">
    <desc>Backdrop plate.</desc>
    <media id="primary" src="media/imports/backdrop.png" name="Backdrop" />
  </variant>
</entity>
"#;

const IMAGE_NODE_XML: &str = r#"<image-gen id="shot" name="Dual Shot">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao} and @{suqing} stand in a corridor.</prompt>
</image-gen>
"#;

fn symbol(value: &str) -> SymbolId {
    SymbolId::parse(value).expect("symbol")
}

fn node_key(value: &str) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(symbol("main")),
        symbol(value),
    )
}

fn path(value: &str) -> WorkspacePath {
    WorkspacePath::parse(value).expect("workspace path")
}

async fn create_project(handle: &AppHandle, temp: &tempfile::TempDir) {
    let directory = temp.path().join("pose-studio");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory, "Pose Studio")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
}

fn portrait_png(rgba: [u8; 4]) -> Vec<u8> {
    let size = PreviewSize::new(8, 8).expect("preview size");
    let pixels = rgba.iter().copied().cycle().take(8 * 8 * 4).collect();
    let frame = PreviewFrame::from_rgba8(size, pixels).expect("preview frame");
    encode_frame_png(&frame).expect("portrait png")
}

async fn write_text(handle: &AppHandle, file: &str, contents: &str) {
    handle
        .write_project_file(&path(file), contents, None)
        .await
        .expect("write project text");
}

async fn write_bytes(handle: &AppHandle, file: &str, contents: Vec<u8>) {
    let epoch = handle.project_epoch().expect("project epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path(file),
                contents,
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write project bytes");
}

async fn read_bytes(handle: &AppHandle, file: &WorkspacePath) -> Vec<u8> {
    handle
        .read_project_file(file)
        .await
        .expect("read project file")
}

async fn pose_scene_with_pin(handle: &AppHandle) -> PoseScene {
    let mut scene = PoseScene::dual_default();
    if let Some(first) = scene.subjects.get_mut(0) {
        first.entity_reference = Some(String::from("linxiao"));
        first.root_position = Vec3::new(-0.04, 0.96, 0.0);
        first.joint_positions = rest_joint_positions(first.root_position, 0.0, first.proportions);
    }
    if let Some(second) = scene.subjects.get_mut(1) {
        second.entity_reference = Some(String::from("suqing"));
        second.root_position = Vec3::new(0.04, 0.96, 0.0);
        second.joint_positions =
            rest_joint_positions(second.root_position, 0.0, second.proportions);
    }

    let viewport = PreviewSize::new(320, 240).expect("viewport");
    let drag = JointDragTarget::new(
        "subject_1",
        SkeletonJoint::HandRight,
        Vec3::new(0.0, 1.1, 0.25),
        0.9,
    );
    let outcome = handle
        .pose_drag_joint(scene, OrbitCamera::default(), viewport, Some(&drag))
        .expect("drag solve");
    assert!(outcome.report.cross_subject_collisions_resolved > 0);
    assert!(outcome.report.max_residual_penetration < 0.08);

    let mut scene = outcome.scene;
    scene.subjects[0].pins.push(ContactPin::new(
        SkeletonJoint::HandRight,
        ContactPinTarget::SubjectJoint {
            target_subject_id: String::from("subject_2"),
            target_joint: SkeletonJoint::HandLeft,
            offset: Vec3::new(-0.04, 0.0, 0.0),
        },
        0.95,
    ));
    let pin_drag = JointDragTarget::new(
        "subject_2",
        SkeletonJoint::HandLeft,
        Vec3::new(0.18, 1.32, 0.15),
        0.9,
    );
    let pinned = handle
        .pose_drag_joint(scene, OrbitCamera::default(), viewport, Some(&pin_drag))
        .expect("pinned drag solve");
    let hand_a = pinned.scene.subjects[0].joint_position(SkeletonJoint::HandRight);
    let hand_b = pinned.scene.subjects[1].joint_position(SkeletonJoint::HandLeft);
    assert!(hand_a.distance(hand_b) < 0.3);
    pinned.scene
}

#[tokio::test]
async fn pose_adoption_writes_entity_channels_and_binds_image_node() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let seeded = handle.semantic_snapshot().expect("seeded snapshot");
    assert!(
        seeded.row("linxiao").is_some(),
        "{:?}",
        seeded.diagnostics("entities/linxiao.xml")
    );
    assert!(
        seeded.row("suqing").is_some(),
        "{:?}",
        seeded.diagnostics("entities/suqing.xml")
    );
    assert!(seeded.diagnostics("entities/linxiao.xml").is_empty());

    let scene = pose_scene_with_pin(&handle).await;
    let export_size = PreviewSize::new(384, 384).expect("export size");
    let request = PoseAdoptionRequest::new(
        symbol("pose_duo"),
        "Duo Pose",
        scene,
        OrbitCamera::default(),
        export_size,
    )
    .with_target_image_node(node_key("shot"))
    .with_depth_control(true);
    let receipt = handle
        .pose_adopt_to_image_node(request, CancellationToken::new())
        .await
        .expect("adopt pose");

    assert_eq!(receipt.pose_id(), &symbol("pose_duo"));
    assert_eq!(
        receipt.entity_path().as_str(),
        "entities/poses/pose_duo.xml"
    );
    assert!(receipt.reference_sheet_path().is_none());
    assert_eq!(receipt.compiled_prompt().required_reference_images, 4);
    assert!(
        receipt
            .compiled_prompt()
            .prompt
            .contains("Image 3 (linxiao)")
    );
    assert!(
        receipt
            .compiled_prompt()
            .prompt
            .contains("Image 4 (suqing)")
    );
    assert!(
        receipt
            .compiled_prompt()
            .requires_composite_sheet_for_two_slot_models
    );

    let entity_xml = String::from_utf8(read_bytes(&handle, receipt.entity_path()).await)
        .expect("entity xml text");
    assert!(entity_xml.contains("variant id=\"render\""));
    assert!(entity_xml.contains("variant id=\"depth\""));
    assert!(entity_xml.contains("variant id=\"openpose\""));
    assert!(!entity_xml.contains("variant id=\"sheet\""));
    assert!(entity_xml.contains("Mannequin #1 (blue mannequin"));
    assert!(entity_xml.contains("Remove all mannequin surfaces"));

    for media_path in [
        receipt.render_media_path(),
        receipt.depth_media_path(),
        receipt.openpose_media_path(),
    ] {
        let bytes = read_bytes(&handle, media_path).await;
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
    }

    let pose_json = read_bytes(&handle, &path("media/imports/pose_duo.pose.json")).await;
    let persisted = PoseStudioDocument::parse_json(&pose_json).expect("pose document");
    assert_eq!(persisted.version, 1);
    assert!(!persisted.compose_two_slot_sheet);
    assert_eq!(persisted.scene.subjects.len(), 2);
    assert!(
        persisted.scene.subjects[0]
            .pins
            .iter()
            .any(|pin| pin.joint == SkeletonJoint::HandRight)
    );

    let node_xml = String::from_utf8(read_bytes(&handle, &path("canvases/main/nodes/shot.xml")).await)
        .expect("node xml text");
    assert!(node_xml.contains("role=\"control-pose\" target=\"pose_duo/render\""));
    assert!(node_xml.contains("role=\"control-depth\" target=\"pose_duo/depth\""));
    assert!(node_xml.contains("role=\"reference-image\" target=\"linxiao\""));
    assert!(node_xml.contains("role=\"reference-image\" target=\"suqing\""));

    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh after adoption");
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(snapshot.row("pose_duo").is_some());
    assert!(
        snapshot
            .diagnostics("entities/poses/pose_duo.xml")
            .is_empty()
    );
    assert!(
        snapshot.diagnostics("canvases/main/nodes/shot.xml").is_empty(),
        "{:?}",
        snapshot.diagnostics("canvases/main/nodes/shot.xml")
    );

    let loaded = handle
        .pose_load_for_image_node(node_key("shot"), CancellationToken::new())
        .await
        .expect("load adopted pose")
        .expect("adopted pose document");
    assert_eq!(loaded.pose_id(), &symbol("pose_duo"));
    assert_eq!(loaded.document().scene.subjects.len(), 2);
    assert!(!loaded.document().compose_two_slot_sheet);
    assert!(
        loaded.document().scene.subjects[0]
            .pins
            .iter()
            .any(|pin| pin.joint == SkeletonJoint::HandRight)
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn pose_adoption_composes_two_slot_reference_sheet() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let seeded = handle.semantic_snapshot().expect("seeded snapshot");
    assert!(
        seeded.row("linxiao").is_some(),
        "{:?}",
        seeded.diagnostics("entities/linxiao.xml")
    );
    assert!(
        seeded.row("suqing").is_some(),
        "{:?}",
        seeded.diagnostics("entities/suqing.xml")
    );
    assert!(seeded.diagnostics("entities/linxiao.xml").is_empty());

    let scene = pose_scene_with_pin(&handle).await;
    assert!(scene.subjects[0].entity_reference.is_some());
    assert!(scene.subjects[1].entity_reference.is_some());
    let custom_camera = OrbitCamera::default().orbit_by(24.0, 8.0);
    let request = PoseAdoptionRequest::new(
        symbol("pose_sheet"),
        "Sheet Pose",
        scene,
        custom_camera,
        PreviewSize::new(384, 384).expect("export size"),
    )
    .with_target_image_node(node_key("shot"))
    .with_depth_control(true)
    .with_composite_sheet(true);
    let receipt = handle
        .pose_adopt_to_image_node(request, CancellationToken::new())
        .await
        .expect("adopt pose with sheet");

    let sheet_path = receipt.reference_sheet_path().expect("reference sheet");
    assert_eq!(sheet_path.as_str(), "media/imports/pose_sheet-sheet.png");
    let sheet_bytes = read_bytes(&handle, sheet_path).await;
    assert!(sheet_bytes.starts_with(&[0x89, b'P', b'N', b'G']));
    assert_eq!(receipt.compiled_prompt().required_reference_images, 2);
    assert!(
        receipt
            .compiled_prompt()
            .prompt
            .contains("panel #1 (blue border")
    );
    assert!(
        receipt
            .compiled_prompt()
            .prompt
            .contains("panel #2 (orange border")
    );

    let entity_xml = String::from_utf8(read_bytes(&handle, receipt.entity_path()).await)
        .expect("entity xml text");
    assert!(entity_xml.contains("variant id=\"sheet\""));
    assert!(entity_xml.contains("media/imports/pose_sheet-sheet.png"));

    let node_xml = String::from_utf8(read_bytes(&handle, &path("canvases/main/nodes/shot.xml")).await)
        .expect("node xml text");
    assert!(node_xml.contains("role=\"reference-image\" target=\"pose_sheet/sheet\""));
    assert!(node_xml.contains("role=\"control-pose\" target=\"pose_sheet/render\""));
    assert!(!node_xml.contains("role=\"control-depth\""));

    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh after sheet adoption");
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(
        snapshot
            .diagnostics("entities/poses/pose_sheet.xml")
            .is_empty()
    );
    assert!(
        snapshot.diagnostics("canvases/main/nodes/shot.xml").is_empty(),
        "{:?}",
        snapshot.diagnostics("canvases/main/nodes/shot.xml")
    );

    let reloaded = handle
        .pose_load_for_image_node(node_key("shot"), CancellationToken::new())
        .await
        .expect("reload sheet pose")
        .expect("sheet pose document");
    assert_eq!(reloaded.pose_id(), &symbol("pose_sheet"));
    assert!(reloaded.document().compose_two_slot_sheet);
    assert_eq!(reloaded.document().camera, custom_camera);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn repeated_adoption_replaces_single_value_controls_without_duplicates() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(node_key("shot"), "style-reference", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("style reference binding");

    let first_scene = pose_scene_with_pin(&handle).await;
    let first_request = PoseAdoptionRequest::new(
        symbol("pose_repeat"),
        "Repeat Pose",
        first_scene,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"));
    handle
        .pose_adopt_to_image_node(first_request, CancellationToken::new())
        .await
        .expect("first adoption");
    let mut second_scene = pose_scene_with_pin(&handle).await;
    second_scene.subjects[0].set_joint_position(SkeletonJoint::HandLeft, Vec3::new(-0.5, 1.4, 0.2));
    let second_request = PoseAdoptionRequest::new(
        symbol("pose_repeat"),
        "Repeat Pose",
        second_scene,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"));
    handle
        .pose_adopt_to_image_node(second_request, CancellationToken::new())
        .await
        .expect("second adoption");

    let node_xml = String::from_utf8(read_bytes(&handle, &path("canvases/main/nodes/shot.xml")).await)
        .expect("node xml text");
    assert_eq!(
        node_xml
            .matches("role=\"control-pose\" target=\"pose_repeat/render\"")
            .count(),
        1
    );
    assert_eq!(
        node_xml
            .matches("role=\"control-depth\" target=\"pose_repeat/depth\"")
            .count(),
        1
    );
    assert_eq!(
        node_xml
            .matches("role=\"reference-image\" target=\"linxiao\"")
            .count(),
        1
    );
    assert_eq!(
        node_xml
            .matches("role=\"reference-image\" target=\"suqing\"")
            .count(),
        1
    );

    let sheet_scene = pose_scene_with_pin(&handle).await;
    let sheet_request = PoseAdoptionRequest::new(
        symbol("pose_repeat"),
        "Repeat Pose",
        sheet_scene,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"))
    .with_composite_sheet(true);
    handle
        .pose_adopt_to_image_node(sheet_request, CancellationToken::new())
        .await
        .expect("switch to two-slot sheet");

    let switched_xml = String::from_utf8(read_bytes(&handle, &path("canvases/main/nodes/shot.xml")).await)
        .expect("switched node xml text");
    assert!(switched_xml.contains("role=\"control-pose\" target=\"pose_repeat/render\""));
    assert!(switched_xml.contains("role=\"reference-image\" target=\"pose_repeat/sheet\""));
    assert!(!switched_xml.contains("role=\"control-depth\""));
    assert!(!switched_xml.contains("role=\"reference-image\" target=\"linxiao\""));
    assert!(!switched_xml.contains("role=\"reference-image\" target=\"suqing\""));
    assert!(switched_xml.contains("role=\"style-reference\" target=\"linxiao\""));

    let loaded_sheet = handle
        .pose_load_for_image_node(node_key("shot"), CancellationToken::new())
        .await
        .expect("reload switched sheet")
        .expect("sheet document");
    assert!(loaded_sheet.document().compose_two_slot_sheet);

    let standard_again = PoseAdoptionRequest::new(
        symbol("pose_repeat"),
        "Repeat Pose",
        pose_scene_with_pin(&handle).await,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"))
    .with_composite_sheet(false);
    handle
        .pose_adopt_to_image_node(standard_again, CancellationToken::new())
        .await
        .expect("switch back to standard mode");
    let loaded_standard = handle
        .pose_load_for_image_node(node_key("shot"), CancellationToken::new())
        .await
        .expect("reload switched standard")
        .expect("standard document");
    assert!(!loaded_standard.document().compose_two_slot_sheet);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn pose_adoption_rejects_missing_character_before_writing_orphan_files() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let mut scene = PoseScene::dual_default();
    scene.subjects[0].entity_reference = Some(String::from("linxiao"));
    scene.subjects[1].entity_reference = Some(String::from("ghost_character"));
    let request = PoseAdoptionRequest::new(
        symbol("pose_orphan"),
        "Orphan Guard Pose",
        scene,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"));
    let result = handle
        .pose_adopt_to_image_node(request, CancellationToken::new())
        .await;
    assert!(result.is_err());
    assert!(
        handle
            .read_project_file(&path("entities/poses/pose_orphan.xml"))
            .await
            .is_err()
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn pose_adoption_does_not_commit_assets_when_node_binding_fails() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    std::fs::write(
        temp.path().join("pose-studio/canvases/main/nodes/shot.xml"),
        b"<image-gen id=\"shot\"",
    )
    .expect("corrupt node");

    let request = PoseAdoptionRequest::new(
        symbol("pose_partial"),
        "Partial Pose",
        pose_scene_with_pin(&handle).await,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"));
    let result = handle
        .pose_adopt_to_image_node(request, CancellationToken::new())
        .await;
    assert!(result.is_err());
    for file in [
        "entities/poses/pose_partial.xml",
        "media/imports/pose_partial-render.png",
        "media/imports/pose_partial-depth.png",
        "media/imports/pose_partial-openpose.png",
        "media/imports/pose_partial.pose.json",
    ] {
        assert!(
            handle.read_project_file(&path(file)).await.is_err(),
            "{file} should not be committed"
        );
    }

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn pose_adoption_undoes_assets_and_binding_in_one_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let request = PoseAdoptionRequest::new(
        symbol("pose_undo"),
        "Undo Pose",
        pose_scene_with_pin(&handle).await,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"));
    let receipt = handle
        .pose_adopt_to_image_node(request, CancellationToken::new())
        .await
        .expect("adopt pose");
    assert_eq!(
        receipt.entity_transaction().transaction(),
        receipt
            .node_binding_transaction()
            .expect("node binding receipt")
            .transaction()
    );

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert!(
        handle
            .read_project_file(&path("entities/poses/pose_undo.xml"))
            .await
            .is_err()
    );
    assert!(
        handle
            .read_project_file(&path("media/imports/pose_undo-render.png"))
            .await
            .is_err()
    );
    let node_xml = String::from_utf8(read_bytes(&handle, &path("canvases/main/nodes/shot.xml")).await)
        .expect("node xml text");
    assert!(!node_xml.contains("control-pose"));
    assert!(node_xml.contains("stand in a corridor"));

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn pose_adoption_preserves_unmanaged_reference_images() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_text(&handle, "entities/backdrop.xml", BACKDROP_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/backdrop.png",
        portrait_png([30, 30, 30, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(node_key("shot"), "reference-image", "backdrop"),
            CancellationToken::new(),
        )
        .await
        .expect("manual reference binding");

    let request = PoseAdoptionRequest::new(
        symbol("pose_manual_ref"),
        "Manual Reference Pose",
        pose_scene_with_pin(&handle).await,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"));
    handle
        .pose_adopt_to_image_node(request, CancellationToken::new())
        .await
        .expect("adopt pose");

    let node_xml = String::from_utf8(read_bytes(&handle, &path("canvases/main/nodes/shot.xml")).await)
        .expect("node xml text");
    assert!(node_xml.contains("role=\"reference-image\" target=\"backdrop\""));
    assert!(node_xml.contains("role=\"reference-image\" target=\"linxiao\""));
    assert!(node_xml.contains("role=\"reference-image\" target=\"suqing\""));

    app.shutdown().await.expect("shutdown");
}

#[cfg(feature = "test-support")]
#[tokio::test]
async fn pose_adoption_rejects_models_without_pose_slots() {
    let temp = tempfile::tempdir().expect("temp");
    let schema = ModelParameterSchema::new("studio", "image-preview", "image", MediaType::Image)
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 4));
    let mut descriptor = ProviderDescriptor::new("studio", "Studio", "1.0");
    descriptor.models.push(ProviderModel::new(
        "image-preview",
        "Image Preview",
        ProviderModelType::Image,
    ));
    let provider = Arc::new(ScriptedMediaProvider::new(descriptor).with_schema(schema));
    let ports = PlatformPorts::default().with_semantic_media_provider(provider);
    let (mut app, handle) = common::start_app_with_ports(&temp, ports).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let request = PoseAdoptionRequest::new(
        symbol("pose_no_slots"),
        "Unsupported Pose",
        pose_scene_with_pin(&handle).await,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"));
    let error = handle
        .pose_adopt_to_image_node(request, CancellationToken::new())
        .await
        .expect_err("model without pose slots");
    assert_eq!(error.code().as_str(), "project_model.ref.slot_unavailable");
    assert!(
        handle
            .read_project_file(&path("entities/poses/pose_no_slots.xml"))
            .await
            .is_err()
    );
    let node_xml = String::from_utf8(read_bytes(&handle, &path("canvases/main/nodes/shot.xml")).await)
        .expect("node xml text");
    assert!(!node_xml.contains("control-pose"));

    app.shutdown().await.expect("shutdown");
}

#[cfg(feature = "test-support")]
#[tokio::test]
async fn pose_adoption_rejects_stale_project_after_switch_during_export() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let other_directory = temp.path().join("pose-switch-target");
    std::fs::create_dir_all(&other_directory).expect("other project directory");
    handle
        .create_semantic_project(NewSemanticProject::new(
            other_directory.clone(),
            "Switch Target",
        ))
        .await
        .expect("create other project");
    write_text(&handle, "entities/linxiao.xml", FIRST_CHARACTER_XML).await;
    write_text(&handle, "entities/suqing.xml", SECOND_CHARACTER_XML).await;
    write_bytes(
        &handle,
        "media/imports/linxiao.png",
        portrait_png([52, 92, 160, 255]),
    )
    .await;
    write_bytes(
        &handle,
        "media/imports/suqing.png",
        portrait_png([170, 82, 48, 255]),
    )
    .await;
    write_text(&handle, "canvases/main/nodes/shot.xml", IMAGE_NODE_XML).await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh other snapshot");
    handle
        .open_project(ProjectLocation::new(temp.path().join("pose-studio")))
        .await
        .expect("reopen original project");

    let gate = Arc::new(PoseExportGate::new());
    handle.install_pose_export_gate(gate.clone());
    let request = PoseAdoptionRequest::new(
        symbol("pose_switch"),
        "Switch Pose",
        pose_scene_with_pin(&handle).await,
        OrbitCamera::default(),
        PreviewSize::new(256, 256).expect("export size"),
    )
    .with_target_image_node(node_key("shot"));
    let adopting = {
        let handle = handle.clone();
        tokio::spawn(async move {
            handle
                .pose_adopt_to_image_node(request, CancellationToken::new())
                .await
        })
    };
    gate.wait_started().await;
    handle
        .open_project(ProjectLocation::new(other_directory))
        .await
        .expect("switch project during export");
    gate.release();
    let error = adopting
        .await
        .expect("adoption task")
        .expect_err("stale adoption");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    assert!(
        handle
            .read_project_file(&path("entities/poses/pose_switch.xml"))
            .await
            .is_err()
    );
    let node_xml = String::from_utf8(read_bytes(&handle, &path("canvases/main/nodes/shot.xml")).await)
        .expect("node xml text");
    assert!(!node_xml.contains("control-pose"));

    handle.clear_pose_export_gate();
    app.shutdown().await.expect("shutdown");
}
