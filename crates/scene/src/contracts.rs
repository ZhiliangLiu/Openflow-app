pub use crate::error::{SceneError, SceneErrorCode};
pub use crate::frame::{
    OrbitCamera, PreviewFrame, PreviewQuality, PreviewSize, SceneConfig, SceneContext,
};
pub use crate::math::{Quat, SegmentClosestPoints, Vec2, Vec3};
pub use crate::physics::{
    BodyProportions, CapsuleSegment, ContactPin, ContactPinTarget, JOINT_COUNT, JointDragTarget,
    MANNEQUIN_PALETTE, MAX_POSE_SUBJECTS, MannequinPaletteEntry, PhysicsSolveReport, PosePreset,
    PoseScene, PoseStudioDocument, PoseSubject, SceneProp, SkeletonJoint, build_subject_capsules,
    palette_entry_for_index, rest_joint_positions, solve_pose_scene,
};
pub use crate::pose_renderer::{
    CompiledPosePrompt, DepthPlacement, HorizontalPlacement, PoseExportBundle,
    PoseInteractionProjection, PoseRenderBackend, PoseRenderChannel, PoseRenderer,
    PoseSubjectMapping, ProjectedGizmoAxes, ProjectedJoint, build_pose_prompt,
    build_pose_prompt_with_slots, compose_color_coded_reference_sheet, encode_frame_png,
};
