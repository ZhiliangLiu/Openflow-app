use scene::{
    ContactPin, ContactPinTarget, HorizontalPlacement, JointDragTarget, OrbitCamera, PosePreset,
    PoseRenderChannel, PoseRenderer, PoseScene, PoseStudioDocument, PoseSubject, PreviewQuality,
    PreviewSize, SceneConfig, SceneContext, SceneErrorCode, SkeletonJoint, Vec3, build_pose_prompt,
    build_pose_prompt_with_slots, compose_color_coded_reference_sheet, encode_frame_png,
    solve_pose_scene,
};
use types::CancellationToken;

#[test]
fn dual_mannequin_collision_resolves_penetration() {
    let mut scene = PoseScene::dual_default();
    if let Some(first) = scene.subjects.get_mut(0) {
        first.root_position = Vec3::new(-0.04, 0.96, 0.0);
        first.joint_positions =
            scene::rest_joint_positions(first.root_position, 0.0, first.proportions);
    }
    if let Some(second) = scene.subjects.get_mut(1) {
        second.root_position = Vec3::new(0.04, 0.96, 0.0);
        second.joint_positions =
            scene::rest_joint_positions(second.root_position, 0.0, second.proportions);
    }

    let report = solve_pose_scene(&mut scene, None);
    assert!(report.is_ok());
    if let Ok(summary) = report {
        assert!(summary.cross_subject_collisions_resolved > 0);
        assert!(summary.max_residual_penetration < 0.05);
    }
    let first_pelvis = scene.subjects[0].joint_position(SkeletonJoint::Pelvis);
    let second_pelvis = scene.subjects[1].joint_position(SkeletonJoint::Pelvis);
    assert!(first_pelvis.distance(second_pelvis) > 0.18);
}

#[test]
fn ground_collision_keeps_feet_above_floor() {
    let mut scene = PoseScene::default();
    let drag = JointDragTarget::new(
        "subject_1",
        SkeletonJoint::FootLeft,
        Vec3::new(-0.15, -0.60, 0.0),
        1.0,
    );
    let report = solve_pose_scene(&mut scene, Some(&drag));
    assert!(report.is_ok());
    if let Ok(summary) = report {
        assert!(summary.environment_collisions_resolved > 0);
    }
    let foot_y = scene.subjects[0].joint_position(SkeletonJoint::FootLeft).y;
    assert!(foot_y >= 0.03);
}

#[test]
fn contact_pin_links_dual_mannequin_hands_during_drag() {
    let mut scene = PoseScene::from_preset(PosePreset::DualHandHold);
    scene.subjects[0].pins.push(ContactPin::new(
        SkeletonJoint::HandRight,
        ContactPinTarget::SubjectJoint {
            target_subject_id: String::from("subject_2"),
            target_joint: SkeletonJoint::HandLeft,
            offset: Vec3::new(-0.04, 0.0, 0.0),
        },
        0.95,
    ));
    let drag = JointDragTarget::new(
        "subject_2",
        SkeletonJoint::HandLeft,
        Vec3::new(0.18, 1.32, 0.15),
        0.9,
    );
    let report = solve_pose_scene(&mut scene, Some(&drag));
    assert!(report.is_ok());
    let hand_a = scene.subjects[0].joint_position(SkeletonJoint::HandRight);
    let hand_b = scene.subjects[1].joint_position(SkeletonJoint::HandLeft);
    assert!(hand_a.distance(hand_b) < 0.25);
}

#[test]
fn multi_person_prompt_binds_color_badge_and_screen_position() {
    let mut scene = PoseScene::dual_default();
    scene.subjects[0].entity_reference = Some(String::from("@{linxiao}"));
    scene.subjects[1].entity_reference = Some(String::from("@{suqing}"));
    let camera = OrbitCamera::default();

    let direct = build_pose_prompt(&scene, camera, false);
    assert!(direct.is_ok());
    if let Ok(compiled) = direct {
        assert_eq!(compiled.required_reference_images, 3);
        assert!(compiled.requires_composite_sheet_for_two_slot_models);
        assert_eq!(compiled.mappings.len(), 2);
        assert_eq!(compiled.mappings[0].horizontal, HorizontalPlacement::Left);
        assert_eq!(compiled.mappings[1].horizontal, HorizontalPlacement::Right);
        assert!(compiled.prompt.contains("blue mannequin"));
        assert!(compiled.prompt.contains("orange mannequin"));
        assert!(compiled.prompt.contains("Image 2 (@{linxiao})"));
        assert!(compiled.prompt.contains("Image 3 (@{suqing})"));
    }

    let sheet = build_pose_prompt(&scene, camera, true);
    assert!(sheet.is_ok());
    if let Ok(compiled) = sheet {
        assert_eq!(compiled.required_reference_images, 2);
        assert!(
            compiled
                .prompt
                .contains("panel #1 (blue border, @{linxiao})")
        );
        assert!(
            compiled
                .prompt
                .contains("panel #2 (orange border, @{suqing})")
        );
    }
}

#[test]
fn prompt_mapping_follows_orbit_camera_direction() {
    let scene = PoseScene::dual_default();
    let front = build_pose_prompt(&scene, OrbitCamera::default(), false);
    assert!(front.is_ok());
    if let Ok(compiled) = front {
        assert_eq!(compiled.mappings[0].horizontal, HorizontalPlacement::Left);
        assert_eq!(compiled.mappings[1].horizontal, HorizontalPlacement::Right);
    }

    let reversed = OrbitCamera::default().orbit_by(180.0, 0.0);
    let back = build_pose_prompt(&scene, reversed, false);
    assert!(back.is_ok());
    if let Ok(compiled) = back {
        assert_eq!(compiled.mappings[0].horizontal, HorizontalPlacement::Right);
        assert_eq!(compiled.mappings[1].horizontal, HorizontalPlacement::Left);
    }
}

#[test]
fn subject_limit_rejects_five_mannequins() {
    let mut scene = PoseScene::default();
    for index in 1..5 {
        scene.subjects.push(PoseSubject::standing(
            format!("subject_{}", index + 1),
            index,
            Vec3::ZERO,
        ));
    }
    let result = solve_pose_scene(&mut scene, None);
    assert!(matches!(
        result,
        Err(error) if error.code() == SceneErrorCode::SubjectLimitExceeded
    ));
}

#[tokio::test]
async fn depth_channel_rasterizes_simple_scene_props() {
    let context = SceneContext::new_sync(SceneConfig::new());
    let renderer = PoseRenderer::new(&context).expect("renderer");
    let mut scene = PoseScene::default();
    for subject in &mut scene.subjects {
        subject.root_position = Vec3::new(12.0, 0.96, 0.0);
        subject.joint_positions =
            scene::rest_joint_positions(subject.root_position, 0.0, subject.proportions);
    }
    scene.props.push(scene::SceneProp::default());
    let size = PreviewSize::new(160, 120).expect("size");
    let (frame, _) = renderer
        .render(
            &scene,
            OrbitCamera::default(),
            size,
            PreviewQuality::Final,
            PoseRenderChannel::Depth,
            CancellationToken::new(),
        )
        .await
        .expect("depth render");
    assert!(
        frame
            .rgba8()
            .chunks(4)
            .any(|pixel| pixel[0] > 0 || pixel[1] > 0 || pixel[2] > 0)
    );
}

#[tokio::test]
async fn pose_renderer_exports_three_channels_and_reference_sheet() {
    let context = SceneContext::new_sync(SceneConfig::new());
    let renderer = PoseRenderer::new(&context);
    assert!(renderer.is_ok());
    let Ok(renderer) = renderer else {
        return;
    };

    let scene = PoseScene::dual_default();
    let camera = OrbitCamera::default();
    let size = PreviewSize::new(320, 240);
    assert!(size.is_ok());
    let Ok(size) = size else {
        return;
    };

    let preview = renderer
        .render(
            &scene,
            camera,
            size,
            PreviewQuality::Interactive,
            PoseRenderChannel::Mannequin,
            CancellationToken::new(),
        )
        .await;
    assert!(preview.is_ok());
    if let Ok((frame, projection)) = preview {
        assert!(frame.size().width() < size.width());
        assert_eq!(projection.joints.len(), 42);
        let png = encode_frame_png(&frame);
        assert!(png.is_ok());
        if let Ok(bytes) = png {
            let sheet = compose_color_coded_reference_sheet(
                &[(&bytes, [74, 144, 217], 1), (&bytes, [230, 126, 34], 2)],
                128,
                160,
            );
            assert!(sheet.is_ok());
            if let Ok(sheet) = sheet {
                let decoded = image::load_from_memory(&sheet)
                    .expect("decode sheet")
                    .to_rgba8();
                assert_eq!(decoded.get_pixel(0, 0).0, [74, 144, 217, 255]);
                assert_eq!(decoded.get_pixel(156, 0).0, [230, 126, 34, 255]);
            }
        }
    }

    let bundle = renderer
        .export_bundle(&scene, camera, size, false, CancellationToken::new())
        .await;
    assert!(bundle.is_ok());
    if let Ok(exported) = bundle {
        assert!(!exported.mannequin_png.is_empty());
        assert!(!exported.depth_png.is_empty());
        assert!(!exported.openpose_png.is_empty());
    }
}

#[test]
fn prompt_slots_account_for_depth_map_and_enforce_two_slot_sheet_budget() {
    let mut scene = PoseScene::dual_default();
    scene.subjects[0].entity_reference = Some(String::from("@{linxiao}"));
    scene.subjects[1].entity_reference = Some(String::from("@{suqing}"));
    let camera = OrbitCamera::default();

    let with_depth = build_pose_prompt_with_slots(&scene, camera, false, true);
    assert!(with_depth.is_ok());
    if let Ok(compiled) = with_depth {
        assert_eq!(compiled.required_reference_images, 4);
        assert_eq!(compiled.mappings[0].reference_image_slot, 3);
        assert_eq!(compiled.mappings[1].reference_image_slot, 4);
        assert!(compiled.prompt.contains("Image 2 (3D depth map)"));
        assert!(compiled.prompt.contains("Image 3 (@{linxiao})"));
        assert!(compiled.prompt.contains("Image 4 (@{suqing})"));
    }

    let two_slot = build_pose_prompt_with_slots(&scene, camera, true, true);
    assert!(two_slot.is_ok());
    if let Ok(compiled) = two_slot {
        assert_eq!(compiled.required_reference_images, 2);
        assert_eq!(compiled.mappings[0].reference_image_slot, 2);
        assert_eq!(compiled.mappings[1].reference_image_slot, 2);
        assert!(
            compiled
                .prompt
                .contains("panel #1 (blue border, @{linxiao}) in Image 2")
        );
    }
}

#[test]
fn duplicate_subject_ids_are_rejected_by_scene_validation() {
    let mut scene = PoseScene::dual_default();
    scene.subjects[1].subject_id = String::from("subject_1");
    let result = solve_pose_scene(&mut scene, None);
    assert!(matches!(
        result,
        Err(error) if error.code() == SceneErrorCode::InvalidPose
    ));
}

#[test]
fn prop_collision_pushes_interior_limb_outside_aabb() {
    let mut scene = PoseScene::default();
    let mut prop = scene::SceneProp::default();
    prop.center = Vec3::new(0.45, 1.0, 0.0);
    prop.half_extents = Vec3::new(0.25, 0.30, 0.25);
    scene.props.push(prop.clone());

    let drag = JointDragTarget::new(
        "subject_1",
        SkeletonJoint::HandRight,
        Vec3::new(0.45, 1.0, 0.0),
        1.0,
    );
    let report = solve_pose_scene(&mut scene, Some(&drag)).expect("solve prop collision");
    assert!(report.environment_collisions_resolved > 0);
    let hand = scene.subjects[0].joint_position(SkeletonJoint::HandRight);
    let min_bound = prop.center - prop.half_extents;
    let max_bound = prop.center + prop.half_extents;
    let clamped = hand.clamp(min_bound, max_bound);
    assert!(hand.distance(clamped) >= 0.02);
}

#[test]
fn duplicate_character_reference_shares_image_slot_without_gaps() {
    let mut scene = PoseScene::dual_default();
    scene.subjects.push(PoseSubject::standing(
        "subject_3",
        2,
        Vec3::new(0.85, 0.0, 0.0),
    ));
    scene.subjects[0].entity_reference = Some(String::from("@{linxiao}"));
    scene.subjects[1].entity_reference = Some(String::from("linxiao"));
    scene.subjects[2].entity_reference = Some(String::from("@{suqing}"));

    let compiled = build_pose_prompt_with_slots(&scene, OrbitCamera::default(), false, true)
        .expect("compiled prompt");
    assert_eq!(compiled.required_reference_images, 4);
    assert_eq!(compiled.mappings[0].reference_image_slot, 3);
    assert_eq!(compiled.mappings[1].reference_image_slot, 3);
    assert_eq!(compiled.mappings[2].reference_image_slot, 4);
    assert!(compiled.prompt.contains("Image 3 (@{linxiao})"));
    assert!(compiled.prompt.contains("Image 3 (linxiao)"));
    assert!(compiled.prompt.contains("Image 4 (@{suqing})"));
}

#[tokio::test]
async fn near_plane_clipping_handles_close_camera_and_straddling_props() {
    let context = SceneContext::new_sync(SceneConfig::new());
    let renderer = PoseRenderer::new(&context).expect("renderer");
    let mut scene = PoseScene::from_preset(PosePreset::SingleSitting);
    scene.props.push(scene::SceneProp::default());
    let close_camera = OrbitCamera::new(0.0, 4.0, 0.85).with_target(Vec3::new(0.0, 0.95, 0.0));
    let size = PreviewSize::new(160, 120).expect("size");
    let (depth_frame, _) = renderer
        .render(
            &scene,
            close_camera,
            size,
            PreviewQuality::Final,
            PoseRenderChannel::Depth,
            CancellationToken::new(),
        )
        .await
        .expect("close depth render");
    assert_eq!(depth_frame.rgba8().len(), 160 * 120 * 4);
    assert_eq!(depth_frame.rgba8()[0..4], [0, 0, 0, 255]);
}

#[test]
fn pose_studio_document_parses_v1_and_legacy_scene_json() {
    let scene = PoseScene::from_preset(PosePreset::DualHandHold);
    let camera = OrbitCamera::default().orbit_by(35.0, 12.0).zoom_by(-0.4);
    let document = PoseStudioDocument::new(scene.clone(), camera, true);

    let v1_json = serde_json::to_vec(&document).expect("serialize v1 document");
    let parsed_v1 = PoseStudioDocument::parse_json(&v1_json).expect("parse v1 document");
    assert_eq!(parsed_v1.version, 1);
    assert_eq!(parsed_v1.camera, camera);
    assert!(parsed_v1.compose_two_slot_sheet);
    assert_eq!(parsed_v1.scene.subjects.len(), 2);

    let legacy_json = serde_json::to_vec(&scene).expect("serialize legacy scene");
    let parsed_legacy = PoseStudioDocument::parse_json(&legacy_json).expect("parse legacy scene");
    assert_eq!(parsed_legacy.version, 1);
    assert_eq!(parsed_legacy.camera, OrbitCamera::default());
    assert!(!parsed_legacy.compose_two_slot_sheet);
    assert_eq!(parsed_legacy.scene.subjects.len(), 2);

    let mut future_doc = document.clone();
    future_doc.version = 2;
    let future_json = serde_json::to_vec(&future_doc).expect("serialize future document");
    assert!(matches!(
        PoseStudioDocument::parse_json(&future_json),
        Err(error) if error.code() == SceneErrorCode::InvalidPose
    ));

    let clamped_json = serde_json::json!({
        "version": 1,
        "scene": scene,
        "camera": {
            "azimuth_degrees": 540.0,
            "elevation_degrees": 120.0,
            "distance": -2.0,
            "target": { "x": 0.0, "y": 0.95, "z": 0.0 },
            "fov_degrees": 0.0
        },
        "compose_two_slot_sheet": false
    });
    let clamped_bytes = serde_json::to_vec(&clamped_json).expect("serialize clamped document");
    let parsed_clamped = PoseStudioDocument::parse_json(&clamped_bytes).expect("clamped camera");
    assert_eq!(parsed_clamped.camera.elevation_degrees(), 85.0);
    assert_eq!(parsed_clamped.camera.distance(), 0.8);
    assert_eq!(parsed_clamped.camera.fov_degrees(), 18.0);
}
