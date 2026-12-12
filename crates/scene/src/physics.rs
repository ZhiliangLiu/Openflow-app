use serde::{Deserialize, Serialize};

use crate::error::{SceneError, SceneErrorCode};
use crate::frame::OrbitCamera;
use crate::math::{Quat, Vec3, closest_point_on_segment, closest_points_between_segments};

pub const MAX_POSE_SUBJECTS: usize = 4;
pub const JOINT_COUNT: usize = 21;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(usize)]
pub enum SkeletonJoint {
    Pelvis = 0,
    Spine = 1,
    Chest = 2,
    Neck = 3,
    Head = 4,
    ShoulderLeft = 5,
    UpperArmLeft = 6,
    ForearmLeft = 7,
    HandLeft = 8,
    ShoulderRight = 9,
    UpperArmRight = 10,
    ForearmRight = 11,
    HandRight = 12,
    ThighLeft = 13,
    ShinLeft = 14,
    FootLeft = 15,
    ToeLeft = 16,
    ThighRight = 17,
    ShinRight = 18,
    FootRight = 19,
    ToeRight = 20,
}

impl SkeletonJoint {
    pub const ALL: [Self; JOINT_COUNT] = [
        Self::Pelvis,
        Self::Spine,
        Self::Chest,
        Self::Neck,
        Self::Head,
        Self::ShoulderLeft,
        Self::UpperArmLeft,
        Self::ForearmLeft,
        Self::HandLeft,
        Self::ShoulderRight,
        Self::UpperArmRight,
        Self::ForearmRight,
        Self::HandRight,
        Self::ThighLeft,
        Self::ShinLeft,
        Self::FootLeft,
        Self::ToeLeft,
        Self::ThighRight,
        Self::ShinRight,
        Self::FootRight,
        Self::ToeRight,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn parent(self) -> Option<Self> {
        match self {
            Self::Pelvis => None,
            Self::Spine => Some(Self::Pelvis),
            Self::Chest => Some(Self::Spine),
            Self::Neck => Some(Self::Chest),
            Self::Head => Some(Self::Neck),
            Self::ShoulderLeft => Some(Self::Chest),
            Self::UpperArmLeft => Some(Self::ShoulderLeft),
            Self::ForearmLeft => Some(Self::UpperArmLeft),
            Self::HandLeft => Some(Self::ForearmLeft),
            Self::ShoulderRight => Some(Self::Chest),
            Self::UpperArmRight => Some(Self::ShoulderRight),
            Self::ForearmRight => Some(Self::UpperArmRight),
            Self::HandRight => Some(Self::ForearmRight),
            Self::ThighLeft => Some(Self::Pelvis),
            Self::ShinLeft => Some(Self::ThighLeft),
            Self::FootLeft => Some(Self::ShinLeft),
            Self::ToeLeft => Some(Self::FootLeft),
            Self::ThighRight => Some(Self::Pelvis),
            Self::ShinRight => Some(Self::ThighRight),
            Self::FootRight => Some(Self::ShinRight),
            Self::ToeRight => Some(Self::FootRight),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pelvis => "pelvis",
            Self::Spine => "spine",
            Self::Chest => "chest",
            Self::Neck => "neck",
            Self::Head => "head",
            Self::ShoulderLeft => "shoulder_l",
            Self::UpperArmLeft => "upper_arm_l",
            Self::ForearmLeft => "forearm_l",
            Self::HandLeft => "hand_l",
            Self::ShoulderRight => "shoulder_r",
            Self::UpperArmRight => "upper_arm_r",
            Self::ForearmRight => "forearm_r",
            Self::HandRight => "hand_r",
            Self::ThighLeft => "thigh_l",
            Self::ShinLeft => "shin_l",
            Self::FootLeft => "foot_l",
            Self::ToeLeft => "toe_l",
            Self::ThighRight => "thigh_r",
            Self::ShinRight => "shin_r",
            Self::FootRight => "foot_r",
            Self::ToeRight => "toe_r",
        }
    }

    pub const fn mirrored(self) -> Self {
        match self {
            Self::Pelvis => Self::Pelvis,
            Self::Spine => Self::Spine,
            Self::Chest => Self::Chest,
            Self::Neck => Self::Neck,
            Self::Head => Self::Head,
            Self::ShoulderLeft => Self::ShoulderRight,
            Self::UpperArmLeft => Self::UpperArmRight,
            Self::ForearmLeft => Self::ForearmRight,
            Self::HandLeft => Self::HandRight,
            Self::ShoulderRight => Self::ShoulderLeft,
            Self::UpperArmRight => Self::UpperArmLeft,
            Self::ForearmRight => Self::ForearmLeft,
            Self::HandRight => Self::HandLeft,
            Self::ThighLeft => Self::ThighRight,
            Self::ShinLeft => Self::ShinRight,
            Self::FootLeft => Self::FootRight,
            Self::ToeLeft => Self::ToeRight,
            Self::ThighRight => Self::ThighLeft,
            Self::ShinRight => Self::ShinLeft,
            Self::FootRight => Self::FootLeft,
            Self::ToeRight => Self::ToeLeft,
        }
    }

    pub const fn inverse_mass(self) -> f32 {
        match self {
            Self::Pelvis => 0.35,
            Self::Spine | Self::Chest => 0.55,
            Self::Neck | Self::Head => 0.85,
            Self::ShoulderLeft | Self::ShoulderRight => 0.65,
            Self::UpperArmLeft | Self::UpperArmRight | Self::ThighLeft | Self::ThighRight => 0.85,
            Self::ForearmLeft | Self::ForearmRight | Self::ShinLeft | Self::ShinRight => 0.95,
            Self::HandLeft
            | Self::HandRight
            | Self::FootLeft
            | Self::FootRight
            | Self::ToeLeft
            | Self::ToeRight => 1.0,
        }
    }

    pub fn swing_twist_limits_radians(self) -> (f32, f32, f32) {
        match self {
            Self::Pelvis => (
                std::f32::consts::PI,
                -std::f32::consts::PI,
                std::f32::consts::PI,
            ),
            Self::Spine => (0.65, -0.55, 0.55),
            Self::Chest => (0.70, -0.60, 0.60),
            Self::Neck => (0.75, -0.95, 0.95),
            Self::Head => (0.65, -0.80, 0.80),
            Self::ShoulderLeft | Self::ShoulderRight => (0.50, -0.35, 0.35),
            Self::UpperArmLeft | Self::UpperArmRight => (2.15, -1.35, 1.35),
            Self::ForearmLeft | Self::ForearmRight => (2.35, -0.25, 0.25),
            Self::HandLeft | Self::HandRight => (1.15, -0.85, 0.85),
            Self::ThighLeft | Self::ThighRight => (1.95, -0.85, 0.85),
            Self::ShinLeft | Self::ShinRight => (2.40, -0.15, 0.15),
            Self::FootLeft | Self::FootRight => (0.95, -0.45, 0.45),
            Self::ToeLeft | Self::ToeRight => (0.70, -0.20, 0.20),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BodyProportions {
    pub height_scale: f32,
    pub shoulder_width_scale: f32,
    pub limb_thickness_scale: f32,
}

impl Default for BodyProportions {
    fn default() -> Self {
        Self {
            height_scale: 1.0,
            shoulder_width_scale: 1.0,
            limb_thickness_scale: 1.0,
        }
    }
}

fn sanitize_clamped(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

fn vec3_is_finite(value: Vec3) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite()
}

impl BodyProportions {
    pub fn clamped(self) -> Self {
        let defaults = Self::default();
        Self {
            height_scale: sanitize_clamped(self.height_scale, defaults.height_scale, 0.65, 1.35),
            shoulder_width_scale: sanitize_clamped(
                self.shoulder_width_scale,
                defaults.shoulder_width_scale,
                0.75,
                1.35,
            ),
            limb_thickness_scale: sanitize_clamped(
                self.limb_thickness_scale,
                defaults.limb_thickness_scale,
                0.70,
                1.45,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MannequinPaletteEntry {
    pub name: &'static str,
    pub label_zh: &'static str,
    pub rgb: [u8; 3],
}

impl Default for MannequinPaletteEntry {
    fn default() -> Self {
        Self {
            name: "blue",
            label_zh: "蓝色",
            rgb: [74, 144, 217],
        }
    }
}

pub const MANNEQUIN_PALETTE: [MannequinPaletteEntry; MAX_POSE_SUBJECTS] = [
    MannequinPaletteEntry {
        name: "blue",
        label_zh: "蓝色",
        rgb: [74, 144, 217],
    },
    MannequinPaletteEntry {
        name: "orange",
        label_zh: "橙色",
        rgb: [230, 126, 34],
    },
    MannequinPaletteEntry {
        name: "green",
        label_zh: "绿色",
        rgb: [46, 204, 113],
    },
    MannequinPaletteEntry {
        name: "purple",
        label_zh: "紫色",
        rgb: [155, 89, 182],
    },
];

pub fn palette_entry_for_index(index: usize) -> MannequinPaletteEntry {
    MANNEQUIN_PALETTE[index % MANNEQUIN_PALETTE.len()]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ContactPinTarget {
    WorldPoint {
        position: Vec3,
    },
    GroundPlane,
    SubjectJoint {
        target_subject_id: String,
        target_joint: SkeletonJoint,
        offset: Vec3,
    },
    PropSurface {
        prop_id: String,
        local_offset: Vec3,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContactPin {
    pub joint: SkeletonJoint,
    pub target: ContactPinTarget,
    pub stiffness: f32,
}

impl ContactPin {
    pub fn new(joint: SkeletonJoint, target: ContactPinTarget, stiffness: f32) -> Self {
        Self {
            joint,
            target,
            stiffness: sanitize_clamped(stiffness, Self::default().stiffness, 0.05, 1.0),
        }
    }

    pub fn grounded(joint: SkeletonJoint, stiffness: f32) -> Self {
        Self::new(joint, ContactPinTarget::GroundPlane, stiffness)
    }
}

impl Default for ContactPin {
    fn default() -> Self {
        Self {
            joint: SkeletonJoint::FootLeft,
            target: ContactPinTarget::GroundPlane,
            stiffness: 0.9,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SceneProp {
    pub prop_id: String,
    pub center: Vec3,
    pub half_extents: Vec3,
    pub color_rgb: [u8; 3],
}

impl Default for SceneProp {
    fn default() -> Self {
        Self {
            prop_id: String::from("seat_block"),
            center: Vec3::new(0.0, 0.25, -0.35),
            half_extents: Vec3::new(0.32, 0.25, 0.26),
            color_rgb: [148, 154, 164],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PoseSubject {
    pub subject_id: String,
    pub label: String,
    pub entity_reference: Option<String>,
    pub color_rgb: [u8; 3],
    pub color_name: String,
    pub root_position: Vec3,
    pub root_yaw_degrees: f32,
    pub proportions: BodyProportions,
    pub joint_positions: Vec<Vec3>,
    pub pins: Vec<ContactPin>,
}

impl Default for PoseSubject {
    fn default() -> Self {
        Self::standing("subject_1", 0, Vec3::ZERO)
    }
}

impl PoseSubject {
    pub fn standing(subject_id: impl Into<String>, palette_index: usize, offset: Vec3) -> Self {
        let palette = palette_entry_for_index(palette_index);
        let proportions = BodyProportions::default();
        let root_position = Vec3::new(
            offset.x,
            0.96 * proportions.height_scale + offset.y,
            offset.z,
        );
        let joint_positions = rest_joint_positions(root_position, 0.0, proportions);
        Self {
            subject_id: subject_id.into(),
            label: format!("Character {}", palette_index + 1),
            entity_reference: None,
            color_rgb: palette.rgb,
            color_name: palette.name.to_owned(),
            root_position,
            root_yaw_degrees: 0.0,
            proportions,
            joint_positions,
            pins: Vec::new(),
        }
    }

    pub fn with_entity_reference(mut self, reference: impl Into<String>) -> Self {
        self.entity_reference = Some(reference.into());
        self
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn with_yaw_degrees(mut self, yaw_degrees: f32) -> Self {
        self.root_yaw_degrees = yaw_degrees;
        self.joint_positions =
            rest_joint_positions(self.root_position, self.root_yaw_degrees, self.proportions);
        self
    }

    pub fn ensure_valid_joints(&mut self) {
        if self.joint_positions.len() != JOINT_COUNT {
            self.joint_positions =
                rest_joint_positions(self.root_position, self.root_yaw_degrees, self.proportions);
        }
    }

    pub fn joint_position(&self, joint: SkeletonJoint) -> Vec3 {
        self.joint_positions
            .get(joint.index())
            .copied()
            .unwrap_or(self.root_position)
    }

    pub fn set_joint_position(&mut self, joint: SkeletonJoint, position: Vec3) {
        self.ensure_valid_joints();
        if let Some(slot) = self.joint_positions.get_mut(joint.index()) {
            *slot = position;
        }
    }

    pub fn mirror_pose(&mut self) {
        self.ensure_valid_joints();
        let pivot_x = self.joint_position(SkeletonJoint::Pelvis).x;
        let original = self.joint_positions.clone();
        for joint in SkeletonJoint::ALL {
            let source = original[joint.mirrored().index()];
            let mirrored = Vec3::new(pivot_x - (source.x - pivot_x), source.y, source.z);
            self.joint_positions[joint.index()] = mirrored;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PoseScene {
    pub subjects: Vec<PoseSubject>,
    pub props: Vec<SceneProp>,
    pub anatomical_limits: bool,
    pub ground_collision: bool,
    pub show_identity_badges: bool,
    pub solver_iterations: u32,
}

impl Default for PoseScene {
    fn default() -> Self {
        Self {
            subjects: vec![PoseSubject::standing("subject_1", 0, Vec3::ZERO)],
            props: Vec::new(),
            anatomical_limits: true,
            ground_collision: true,
            show_identity_badges: true,
            solver_iterations: 16,
        }
    }
}

impl PoseScene {
    pub fn validate(&self) -> Result<(), SceneError> {
        if self.subjects.is_empty() {
            return Err(SceneError::new(
                SceneErrorCode::InvalidPose,
                "pose scene must contain at least one mannequin subject",
            ));
        }
        if self.subjects.len() > MAX_POSE_SUBJECTS {
            return Err(SceneError::new(
                SceneErrorCode::SubjectLimitExceeded,
                "pose scene supports at most 4 mannequin subjects",
            ));
        }
        for (index, subject) in self.subjects.iter().enumerate() {
            if subject.subject_id.trim().is_empty() {
                return Err(SceneError::new(
                    SceneErrorCode::InvalidPose,
                    "pose subject id cannot be empty",
                ));
            }
            if self.subjects[..index]
                .iter()
                .any(|previous| previous.subject_id == subject.subject_id)
            {
                return Err(SceneError::new(
                    SceneErrorCode::InvalidPose,
                    "pose scene cannot contain duplicate subject ids",
                ));
            }
            if !vec3_is_finite(subject.root_position) || !subject.root_yaw_degrees.is_finite() {
                return Err(SceneError::new(
                    SceneErrorCode::InvalidPose,
                    "pose subject transform must be finite",
                ));
            }
            if !subject.proportions.height_scale.is_finite()
                || !subject.proportions.shoulder_width_scale.is_finite()
                || !subject.proportions.limb_thickness_scale.is_finite()
            {
                return Err(SceneError::new(
                    SceneErrorCode::InvalidPose,
                    "pose subject proportions must be finite",
                ));
            }
            if subject
                .joint_positions
                .iter()
                .any(|position| !vec3_is_finite(*position))
            {
                return Err(SceneError::new(
                    SceneErrorCode::InvalidPose,
                    "pose subject joint positions must be finite",
                ));
            }
            for pin in &subject.pins {
                if !pin.stiffness.is_finite() {
                    return Err(SceneError::new(
                        SceneErrorCode::InvalidPose,
                        "contact pin stiffness must be finite",
                    ));
                }
                let target_finite = match &pin.target {
                    ContactPinTarget::WorldPoint { position } => vec3_is_finite(*position),
                    ContactPinTarget::GroundPlane => true,
                    ContactPinTarget::SubjectJoint { offset, .. } => vec3_is_finite(*offset),
                    ContactPinTarget::PropSurface { local_offset, .. } => {
                        vec3_is_finite(*local_offset)
                    }
                };
                if !target_finite {
                    return Err(SceneError::new(
                        SceneErrorCode::InvalidPose,
                        "contact pin target coordinates must be finite",
                    ));
                }
            }
        }
        for prop in &self.props {
            if !vec3_is_finite(prop.center) || !vec3_is_finite(prop.half_extents) {
                return Err(SceneError::new(
                    SceneErrorCode::InvalidPose,
                    "scene prop dimensions and position must be finite",
                ));
            }
        }
        Ok(())
    }

    pub fn dual_default() -> Self {
        let mut left_subject = PoseSubject::standing("subject_1", 0, Vec3::new(-0.42, 0.0, 0.0))
            .with_label("Character 1")
            .with_yaw_degrees(18.0);
        let mut right_subject = PoseSubject::standing("subject_2", 1, Vec3::new(0.42, 0.0, 0.0))
            .with_label("Character 2")
            .with_yaw_degrees(-18.0);
        left_subject.pins.push(ContactPin {
            joint: SkeletonJoint::FootLeft,
            target: ContactPinTarget::GroundPlane,
            stiffness: 0.95,
        });
        left_subject.pins.push(ContactPin {
            joint: SkeletonJoint::FootRight,
            target: ContactPinTarget::GroundPlane,
            stiffness: 0.95,
        });
        right_subject.pins.push(ContactPin {
            joint: SkeletonJoint::FootLeft,
            target: ContactPinTarget::GroundPlane,
            stiffness: 0.95,
        });
        right_subject.pins.push(ContactPin {
            joint: SkeletonJoint::FootRight,
            target: ContactPinTarget::GroundPlane,
            stiffness: 0.95,
        });
        Self {
            subjects: vec![left_subject, right_subject],
            ..Self::default()
        }
    }

    pub fn from_preset(preset: PosePreset) -> Self {
        match preset {
            PosePreset::SingleStanding => Self::default(),
            PosePreset::SingleAction => {
                let mut scene = Self::default();
                if let Some(subject) = scene.subjects.first_mut() {
                    let right_hand = subject.joint_position(SkeletonJoint::HandRight)
                        + Vec3::new(0.28, 0.45, 0.25);
                    let left_hand = subject.joint_position(SkeletonJoint::HandLeft)
                        + Vec3::new(-0.22, 0.25, 0.18);
                    subject.set_joint_position(SkeletonJoint::HandRight, right_hand);
                    subject.set_joint_position(SkeletonJoint::HandLeft, left_hand);
                }
                solve_pose_scene_unchecked(&mut scene, None);
                scene
            }
            PosePreset::SingleSitting => {
                let mut scene = Self::default();
                scene.props.push(SceneProp::default());
                if let Some(subject) = scene.subjects.first_mut() {
                    let pelvis = Vec3::new(0.0, 0.56, -0.32);
                    subject.set_joint_position(SkeletonJoint::Pelvis, pelvis);
                    subject
                        .set_joint_position(SkeletonJoint::ShinLeft, Vec3::new(-0.14, 0.48, 0.08));
                    subject
                        .set_joint_position(SkeletonJoint::ShinRight, Vec3::new(0.14, 0.48, 0.08));
                    subject.pins.push(ContactPin {
                        joint: SkeletonJoint::FootLeft,
                        target: ContactPinTarget::GroundPlane,
                        stiffness: 0.95,
                    });
                    subject.pins.push(ContactPin {
                        joint: SkeletonJoint::FootRight,
                        target: ContactPinTarget::GroundPlane,
                        stiffness: 0.95,
                    });
                }
                solve_pose_scene_unchecked(&mut scene, None);
                scene
            }
            PosePreset::DualConfrontation => {
                let mut scene = Self::dual_default();
                if let Some(first) = scene.subjects.get_mut(0) {
                    first.root_position = Vec3::new(-0.52, 0.96, 0.05);
                    first.root_yaw_degrees = 75.0;
                    first.joint_positions = rest_joint_positions(
                        first.root_position,
                        first.root_yaw_degrees,
                        first.proportions,
                    );
                }
                if let Some(second) = scene.subjects.get_mut(1) {
                    second.root_position = Vec3::new(0.52, 0.96, -0.05);
                    second.root_yaw_degrees = -75.0;
                    second.joint_positions = rest_joint_positions(
                        second.root_position,
                        second.root_yaw_degrees,
                        second.proportions,
                    );
                }
                solve_pose_scene_unchecked(&mut scene, None);
                scene
            }
            PosePreset::DualHandHold => {
                let mut scene = Self::dual_default();
                if let Some(first) = scene.subjects.get_mut(0) {
                    first.pins.push(ContactPin {
                        joint: SkeletonJoint::HandRight,
                        target: ContactPinTarget::SubjectJoint {
                            target_subject_id: String::from("subject_2"),
                            target_joint: SkeletonJoint::HandLeft,
                            offset: Vec3::new(-0.04, 0.0, 0.0),
                        },
                        stiffness: 0.95,
                    });
                }
                solve_pose_scene_unchecked(&mut scene, None);
                scene
            }
            PosePreset::DualShoulderRest => {
                let mut scene = Self::dual_default();
                if let Some(first) = scene.subjects.get_mut(0) {
                    first.pins.push(ContactPin {
                        joint: SkeletonJoint::HandRight,
                        target: ContactPinTarget::SubjectJoint {
                            target_subject_id: String::from("subject_2"),
                            target_joint: SkeletonJoint::ShoulderLeft,
                            offset: Vec3::new(0.0, 0.06, 0.03),
                        },
                        stiffness: 0.92,
                    });
                }
                solve_pose_scene_unchecked(&mut scene, None);
                scene
            }
            PosePreset::DualBackToBack => {
                let mut scene = Self::dual_default();
                if let Some(first) = scene.subjects.get_mut(0) {
                    first.root_position = Vec3::new(-0.18, 0.96, 0.0);
                    first.root_yaw_degrees = -90.0;
                    first.joint_positions = rest_joint_positions(
                        first.root_position,
                        first.root_yaw_degrees,
                        first.proportions,
                    );
                }
                if let Some(second) = scene.subjects.get_mut(1) {
                    second.root_position = Vec3::new(0.18, 0.96, 0.0);
                    second.root_yaw_degrees = 90.0;
                    second.joint_positions = rest_joint_positions(
                        second.root_position,
                        second.root_yaw_degrees,
                        second.proportions,
                    );
                }
                solve_pose_scene_unchecked(&mut scene, None);
                scene
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PoseStudioDocument {
    pub version: u32,
    pub scene: PoseScene,
    pub camera: OrbitCamera,
    pub compose_two_slot_sheet: bool,
}

impl Default for PoseStudioDocument {
    fn default() -> Self {
        Self {
            version: 1,
            scene: PoseScene::dual_default(),
            camera: OrbitCamera::default(),
            compose_two_slot_sheet: false,
        }
    }
}

impl PoseStudioDocument {
    pub fn new(scene: PoseScene, camera: OrbitCamera, compose_two_slot_sheet: bool) -> Self {
        Self {
            version: 1,
            scene,
            camera,
            compose_two_slot_sheet,
        }
    }

    pub fn parse_json(bytes: &[u8]) -> Result<Self, SceneError> {
        if let Ok(mut document) = serde_json::from_slice::<Self>(bytes) {
            if document.version != 1 {
                return Err(SceneError::new(
                    SceneErrorCode::InvalidPose,
                    "unsupported pose document version",
                ));
            }
            document.camera = document.camera.validate()?;
            document.scene.validate()?;
            return Ok(document);
        }
        let scene = serde_json::from_slice::<PoseScene>(bytes).map_err(|error| {
            SceneError::new(
                SceneErrorCode::InvalidPose,
                format!("failed to parse pose document: {error}"),
            )
        })?;
        scene.validate()?;
        Ok(Self::new(scene, OrbitCamera::default(), false))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PosePreset {
    SingleStanding,
    SingleAction,
    SingleSitting,
    DualConfrontation,
    DualHandHold,
    DualShoulderRest,
    DualBackToBack,
}

impl PosePreset {
    pub const ALL: [Self; 7] = [
        Self::SingleStanding,
        Self::SingleAction,
        Self::SingleSitting,
        Self::DualConfrontation,
        Self::DualHandHold,
        Self::DualShoulderRest,
        Self::DualBackToBack,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SingleStanding => "single_standing",
            Self::SingleAction => "single_action",
            Self::SingleSitting => "single_sitting",
            Self::DualConfrontation => "dual_confrontation",
            Self::DualHandHold => "dual_hand_hold",
            Self::DualShoulderRest => "dual_shoulder_rest",
            Self::DualBackToBack => "dual_back_to_back",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct JointDragTarget {
    pub subject_id: String,
    pub joint: SkeletonJoint,
    pub world_target: Vec3,
    pub stiffness: f32,
}

impl Default for JointDragTarget {
    fn default() -> Self {
        Self {
            subject_id: String::from("subject_1"),
            joint: SkeletonJoint::HandRight,
            world_target: Vec3::ZERO,
            stiffness: 0.5,
        }
    }
}

impl JointDragTarget {
    pub fn new(
        subject_id: impl Into<String>,
        joint: SkeletonJoint,
        world_target: Vec3,
        stiffness: f32,
    ) -> Self {
        Self {
            subject_id: subject_id.into(),
            joint,
            world_target,
            stiffness: sanitize_clamped(stiffness, Self::default().stiffness, 0.05, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CapsuleSegment {
    pub subject_index: usize,
    pub start_joint: SkeletonJoint,
    pub end_joint: SkeletonJoint,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PhysicsSolveReport {
    pub iterations_run: u32,
    pub self_collisions_resolved: u32,
    pub cross_subject_collisions_resolved: u32,
    pub environment_collisions_resolved: u32,
    pub max_residual_penetration: f32,
}

impl Default for CapsuleSegment {
    fn default() -> Self {
        Self {
            subject_index: 0,
            start_joint: SkeletonJoint::Pelvis,
            end_joint: SkeletonJoint::Spine,
            radius: 0.0,
        }
    }
}

const CAPSULE_BLUEPRINTS: [(SkeletonJoint, SkeletonJoint, f32); 19] = [
    (SkeletonJoint::Pelvis, SkeletonJoint::Spine, 0.125),
    (SkeletonJoint::Spine, SkeletonJoint::Chest, 0.135),
    (SkeletonJoint::Chest, SkeletonJoint::Neck, 0.068),
    (SkeletonJoint::Neck, SkeletonJoint::Head, 0.098),
    (SkeletonJoint::Chest, SkeletonJoint::ShoulderLeft, 0.068),
    (
        SkeletonJoint::ShoulderLeft,
        SkeletonJoint::UpperArmLeft,
        0.056,
    ),
    (
        SkeletonJoint::UpperArmLeft,
        SkeletonJoint::ForearmLeft,
        0.048,
    ),
    (SkeletonJoint::ForearmLeft, SkeletonJoint::HandLeft, 0.038),
    (SkeletonJoint::Chest, SkeletonJoint::ShoulderRight, 0.068),
    (
        SkeletonJoint::ShoulderRight,
        SkeletonJoint::UpperArmRight,
        0.056,
    ),
    (
        SkeletonJoint::UpperArmRight,
        SkeletonJoint::ForearmRight,
        0.048,
    ),
    (SkeletonJoint::ForearmRight, SkeletonJoint::HandRight, 0.038),
    (SkeletonJoint::Pelvis, SkeletonJoint::ThighLeft, 0.082),
    (SkeletonJoint::ThighLeft, SkeletonJoint::ShinLeft, 0.064),
    (SkeletonJoint::ShinLeft, SkeletonJoint::FootLeft, 0.050),
    (SkeletonJoint::FootLeft, SkeletonJoint::ToeLeft, 0.042),
    (SkeletonJoint::Pelvis, SkeletonJoint::ThighRight, 0.082),
    (SkeletonJoint::ThighRight, SkeletonJoint::ShinRight, 0.064),
    (SkeletonJoint::ShinRight, SkeletonJoint::FootRight, 0.050),
];

pub fn build_subject_capsules(
    subject_index: usize,
    proportions: BodyProportions,
) -> Vec<CapsuleSegment> {
    let clamped = proportions.clamped();
    let mut capsules = Vec::with_capacity(CAPSULE_BLUEPRINTS.len() + 1);
    for (start_joint, end_joint, base_radius) in CAPSULE_BLUEPRINTS {
        capsules.push(CapsuleSegment {
            subject_index,
            start_joint,
            end_joint,
            radius: base_radius * clamped.limb_thickness_scale,
        });
    }
    capsules.push(CapsuleSegment {
        subject_index,
        start_joint: SkeletonJoint::FootRight,
        end_joint: SkeletonJoint::ToeRight,
        radius: 0.042 * clamped.limb_thickness_scale,
    });
    capsules
}

fn rest_local_offsets(proportions: BodyProportions) -> [Vec3; JOINT_COUNT] {
    let clamped = proportions.clamped();
    let height = clamped.height_scale;
    let width = clamped.shoulder_width_scale;
    let mut offsets = [Vec3::ZERO; JOINT_COUNT];
    offsets[SkeletonJoint::Pelvis.index()] = Vec3::ZERO;
    offsets[SkeletonJoint::Spine.index()] = Vec3::new(0.0, 0.18 * height, 0.0);
    offsets[SkeletonJoint::Chest.index()] = Vec3::new(0.0, 0.22 * height, 0.0);
    offsets[SkeletonJoint::Neck.index()] = Vec3::new(0.0, 0.14 * height, 0.0);
    offsets[SkeletonJoint::Head.index()] = Vec3::new(0.0, 0.16 * height, 0.02 * height);
    offsets[SkeletonJoint::ShoulderLeft.index()] = Vec3::new(-0.15 * width, 0.06 * height, 0.0);
    offsets[SkeletonJoint::UpperArmLeft.index()] = Vec3::new(-0.08 * width, -0.24 * height, 0.0);
    offsets[SkeletonJoint::ForearmLeft.index()] =
        Vec3::new(-0.03 * width, -0.25 * height, 0.03 * height);
    offsets[SkeletonJoint::HandLeft.index()] =
        Vec3::new(-0.02 * width, -0.13 * height, 0.02 * height);
    offsets[SkeletonJoint::ShoulderRight.index()] = Vec3::new(0.15 * width, 0.06 * height, 0.0);
    offsets[SkeletonJoint::UpperArmRight.index()] = Vec3::new(0.08 * width, -0.24 * height, 0.0);
    offsets[SkeletonJoint::ForearmRight.index()] =
        Vec3::new(0.03 * width, -0.25 * height, 0.03 * height);
    offsets[SkeletonJoint::HandRight.index()] =
        Vec3::new(0.02 * width, -0.13 * height, 0.02 * height);
    offsets[SkeletonJoint::ThighLeft.index()] = Vec3::new(-0.105 * width, -0.06 * height, 0.0);
    offsets[SkeletonJoint::ShinLeft.index()] = Vec3::new(0.0, -0.43 * height, 0.0);
    offsets[SkeletonJoint::FootLeft.index()] = Vec3::new(0.0, -0.42 * height, 0.0);
    offsets[SkeletonJoint::ToeLeft.index()] = Vec3::new(0.0, -0.02 * height, 0.14 * height);
    offsets[SkeletonJoint::ThighRight.index()] = Vec3::new(0.105 * width, -0.06 * height, 0.0);
    offsets[SkeletonJoint::ShinRight.index()] = Vec3::new(0.0, -0.43 * height, 0.0);
    offsets[SkeletonJoint::FootRight.index()] = Vec3::new(0.0, -0.42 * height, 0.0);
    offsets[SkeletonJoint::ToeRight.index()] = Vec3::new(0.0, -0.02 * height, 0.14 * height);
    offsets
}

pub fn rest_joint_positions(
    root_position: Vec3,
    root_yaw_degrees: f32,
    proportions: BodyProportions,
) -> Vec<Vec3> {
    let offsets = rest_local_offsets(proportions);
    let yaw_rotation = Quat::from_axis_angle(Vec3::UNIT_Y, root_yaw_degrees.to_radians());
    let mut positions = vec![root_position; JOINT_COUNT];
    for joint in SkeletonJoint::ALL {
        if let Some(parent) = joint.parent() {
            let parent_position = positions[parent.index()];
            let world_offset = yaw_rotation.rotate_vec3(offsets[joint.index()]);
            positions[joint.index()] = parent_position + world_offset;
        }
    }
    positions
}

pub fn solve_pose_scene(
    scene: &mut PoseScene,
    drag_target: Option<&JointDragTarget>,
) -> Result<PhysicsSolveReport, SceneError> {
    scene.validate()?;
    if let Some(drag) = drag_target
        && (!vec3_is_finite(drag.world_target) || !drag.stiffness.is_finite())
    {
        return Err(SceneError::new(
            SceneErrorCode::InvalidPose,
            "joint drag target must be finite",
        ));
    }
    Ok(solve_pose_scene_unchecked(scene, drag_target))
}

fn solve_pose_scene_unchecked(
    scene: &mut PoseScene,
    drag_target: Option<&JointDragTarget>,
) -> PhysicsSolveReport {
    for subject in &mut scene.subjects {
        subject.ensure_valid_joints();
    }

    let subject_count = scene.subjects.len();
    let mut rest_offsets_per_subject = Vec::with_capacity(subject_count);
    let mut bone_lengths_per_subject = Vec::with_capacity(subject_count);
    let mut all_capsules = Vec::new();
    for (subject_index, subject) in scene.subjects.iter().enumerate() {
        let offsets = rest_local_offsets(subject.proportions);
        let mut lengths = [0.0f32; JOINT_COUNT];
        for joint in SkeletonJoint::ALL {
            if joint.parent().is_some() {
                lengths[joint.index()] = offsets[joint.index()].length();
            }
        }
        rest_offsets_per_subject.push(offsets);
        bone_lengths_per_subject.push(lengths);
        all_capsules.extend(build_subject_capsules(subject_index, subject.proportions));
    }

    let iterations = scene.solver_iterations.clamp(4, 48);
    let mut report = PhysicsSolveReport {
        iterations_run: iterations,
        ..PhysicsSolveReport::default()
    };

    for _ in 0..iterations {
        if let Some(drag) = drag_target
            && let Some(subject) = scene
                .subjects
                .iter_mut()
                .find(|candidate| candidate.subject_id == drag.subject_id)
        {
            let current = subject.joint_position(drag.joint);
            let blended = current.lerp(
                drag.world_target,
                sanitize_clamped(drag.stiffness, 0.5, 0.1, 1.0),
            );
            subject.set_joint_position(drag.joint, blended);
        }

        apply_contact_pins(scene);

        for (subject_index, lengths) in bone_lengths_per_subject.iter().enumerate() {
            let offsets = &rest_offsets_per_subject[subject_index];
            let yaw = scene.subjects[subject_index].root_yaw_degrees;
            let anatomical_limits = scene.anatomical_limits;
            if let Some(subject) = scene.subjects.get_mut(subject_index) {
                enforce_bone_lengths(subject, lengths);
                if anatomical_limits {
                    enforce_anatomical_limits(subject, offsets, yaw);
                }
            }
        }

        resolve_capsule_collisions(scene, &all_capsules, &mut report);

        if scene.ground_collision || !scene.props.is_empty() {
            resolve_environment_collisions(scene, &all_capsules, &mut report);
        }

        for (subject_index, lengths) in bone_lengths_per_subject.iter().enumerate() {
            if let Some(subject) = scene.subjects.get_mut(subject_index) {
                enforce_bone_lengths(subject, lengths);
                subject.root_position = subject.joint_position(SkeletonJoint::Pelvis);
            }
        }
    }

    resolve_capsule_collisions(scene, &all_capsules, &mut report);
    if scene.ground_collision || !scene.props.is_empty() {
        resolve_environment_collisions(scene, &all_capsules, &mut report);
    }
    for subject in &mut scene.subjects {
        subject.root_position = subject.joint_position(SkeletonJoint::Pelvis);
    }

    report.max_residual_penetration = measure_max_penetration(scene, &all_capsules);
    report
}

fn apply_contact_pins(scene: &mut PoseScene) {
    let subject_count = scene.subjects.len();
    for subject_index in 0..subject_count {
        let pins = scene.subjects[subject_index].pins.clone();
        for pin in pins {
            let stiffness = sanitize_clamped(pin.stiffness, 0.9, 0.05, 1.0);
            match pin.target {
                ContactPinTarget::WorldPoint { position } => {
                    let current = scene.subjects[subject_index].joint_position(pin.joint);
                    scene.subjects[subject_index]
                        .set_joint_position(pin.joint, current.lerp(position, stiffness));
                }
                ContactPinTarget::GroundPlane => {
                    let current = scene.subjects[subject_index].joint_position(pin.joint);
                    let target = Vec3::new(current.x, 0.045, current.z);
                    scene.subjects[subject_index]
                        .set_joint_position(pin.joint, current.lerp(target, stiffness));
                }
                ContactPinTarget::SubjectJoint {
                    target_subject_id,
                    target_joint,
                    offset,
                } => {
                    let other_index = scene
                        .subjects
                        .iter()
                        .position(|candidate| candidate.subject_id == target_subject_id);
                    if let Some(other_idx) = other_index {
                        let source_pos = scene.subjects[subject_index].joint_position(pin.joint);
                        let target_pos =
                            scene.subjects[other_idx].joint_position(target_joint) + offset;
                        let delta = (target_pos - source_pos) * stiffness;
                        scene.subjects[subject_index]
                            .set_joint_position(pin.joint, source_pos + delta * 0.75);
                        if other_idx != subject_index {
                            let other_current =
                                scene.subjects[other_idx].joint_position(target_joint);
                            scene.subjects[other_idx]
                                .set_joint_position(target_joint, other_current - delta * 0.25);
                        }
                    }
                }
                ContactPinTarget::PropSurface {
                    prop_id,
                    local_offset,
                } => {
                    if let Some(prop) = scene
                        .props
                        .iter()
                        .find(|candidate| candidate.prop_id == prop_id)
                    {
                        let target = prop.center + local_offset;
                        let current = scene.subjects[subject_index].joint_position(pin.joint);
                        scene.subjects[subject_index]
                            .set_joint_position(pin.joint, current.lerp(target, stiffness));
                    }
                }
            }
        }
    }
}

fn enforce_bone_lengths(subject: &mut PoseSubject, lengths: &[f32; JOINT_COUNT]) {
    for joint in SkeletonJoint::ALL {
        let Some(parent) = joint.parent() else {
            continue;
        };
        let target_length = lengths[joint.index()];
        if target_length <= 1.0e-5 {
            continue;
        }
        let parent_pos = subject.joint_position(parent);
        let child_pos = subject.joint_position(joint);
        let delta = child_pos - parent_pos;
        let current_length = delta.length();
        if current_length <= 1.0e-5 {
            continue;
        }
        let error = current_length - target_length;
        let direction = delta * (1.0 / current_length);
        let parent_weight = parent.inverse_mass();
        let child_weight = joint.inverse_mass();
        let total_weight = parent_weight + child_weight;
        if total_weight <= 1.0e-6 {
            continue;
        }
        let parent_correction = direction * (error * (parent_weight / total_weight));
        let child_correction = direction * (error * (child_weight / total_weight));
        subject.set_joint_position(parent, parent_pos + parent_correction);
        subject.set_joint_position(joint, child_pos - child_correction);
    }
}

fn enforce_anatomical_limits(
    subject: &mut PoseSubject,
    rest_offsets: &[Vec3; JOINT_COUNT],
    root_yaw_degrees: f32,
) {
    let yaw_rotation = Quat::from_axis_angle(Vec3::UNIT_Y, root_yaw_degrees.to_radians());
    for joint in SkeletonJoint::ALL {
        let Some(parent) = joint.parent() else {
            continue;
        };
        let rest_direction = yaw_rotation.rotate_vec3(rest_offsets[joint.index()]);
        let rest_length = rest_direction.length();
        if rest_length <= 1.0e-5 {
            continue;
        }
        let parent_pos = subject.joint_position(parent);
        let child_pos = subject.joint_position(joint);
        let current_vector = child_pos - parent_pos;
        if current_vector.length() <= 1.0e-5 {
            continue;
        }
        let rotation = Quat::from_rotation_arc(rest_direction, current_vector);
        let (max_swing, min_twist, max_twist) = joint.swing_twist_limits_radians();
        let clamped_rotation = rotation.clamp_swing_twist(
            rest_direction.normalize_or(Vec3::UNIT_Y),
            max_swing,
            min_twist,
            max_twist,
        );
        let clamped_vector =
            clamped_rotation.rotate_vec3(rest_direction.normalize_or(Vec3::UNIT_Y)) * rest_length;
        let corrected = parent_pos + clamped_vector;
        subject.set_joint_position(joint, child_pos.lerp(corrected, 0.55));
    }
}

fn capsules_are_adjacent(first: CapsuleSegment, second: CapsuleSegment) -> bool {
    if first.subject_index != second.subject_index {
        return false;
    }
    first.start_joint == second.start_joint
        || first.start_joint == second.end_joint
        || first.end_joint == second.start_joint
        || first.end_joint == second.end_joint
        || is_torso_shoulder_pair(first, second)
}

fn is_torso_shoulder_pair(first: CapsuleSegment, second: CapsuleSegment) -> bool {
    let first_is_torso = matches!(
        first.start_joint,
        SkeletonJoint::Pelvis | SkeletonJoint::Spine | SkeletonJoint::Chest
    ) && matches!(
        first.end_joint,
        SkeletonJoint::Spine
            | SkeletonJoint::Chest
            | SkeletonJoint::Neck
            | SkeletonJoint::ShoulderLeft
            | SkeletonJoint::ShoulderRight
            | SkeletonJoint::ThighLeft
            | SkeletonJoint::ThighRight
    );
    let second_is_torso = matches!(
        second.start_joint,
        SkeletonJoint::Pelvis | SkeletonJoint::Spine | SkeletonJoint::Chest
    ) && matches!(
        second.end_joint,
        SkeletonJoint::Spine
            | SkeletonJoint::Chest
            | SkeletonJoint::Neck
            | SkeletonJoint::ShoulderLeft
            | SkeletonJoint::ShoulderRight
            | SkeletonJoint::ThighLeft
            | SkeletonJoint::ThighRight
    );
    first_is_torso && second_is_torso
}

fn resolve_capsule_collisions(
    scene: &mut PoseScene,
    capsules: &[CapsuleSegment],
    report: &mut PhysicsSolveReport,
) {
    let count = capsules.len();
    for first_index in 0..count {
        for second_index in (first_index + 1)..count {
            let capsule_a = capsules[first_index];
            let capsule_b = capsules[second_index];
            if capsules_are_adjacent(capsule_a, capsule_b) {
                continue;
            }
            let start_a =
                scene.subjects[capsule_a.subject_index].joint_position(capsule_a.start_joint);
            let end_a = scene.subjects[capsule_a.subject_index].joint_position(capsule_a.end_joint);
            let start_b =
                scene.subjects[capsule_b.subject_index].joint_position(capsule_b.start_joint);
            let end_b = scene.subjects[capsule_b.subject_index].joint_position(capsule_b.end_joint);

            let closest = closest_points_between_segments(start_a, end_a, start_b, end_b);
            let min_distance = capsule_a.radius + capsule_b.radius;
            if !closest.distance_squared.is_finite()
                || closest.distance_squared >= min_distance * min_distance
            {
                continue;
            }
            let distance = closest.distance_squared.sqrt();
            let penetration = min_distance - distance;
            let normal = if distance > 1.0e-5 {
                (closest.point_a - closest.point_b) * (1.0 / distance)
            } else {
                Vec3::UNIT_X
            };
            let push = normal * (penetration * 0.52);

            let weight_a_start = 1.0 - closest.parameter_a;
            let weight_a_end = closest.parameter_a;
            let weight_b_start = 1.0 - closest.parameter_b;
            let weight_b_end = closest.parameter_b;

            scene.subjects[capsule_a.subject_index]
                .set_joint_position(capsule_a.start_joint, start_a + push * weight_a_start);
            scene.subjects[capsule_a.subject_index]
                .set_joint_position(capsule_a.end_joint, end_a + push * weight_a_end);
            scene.subjects[capsule_b.subject_index]
                .set_joint_position(capsule_b.start_joint, start_b - push * weight_b_start);
            scene.subjects[capsule_b.subject_index]
                .set_joint_position(capsule_b.end_joint, end_b - push * weight_b_end);

            if capsule_a.subject_index == capsule_b.subject_index {
                report.self_collisions_resolved = report.self_collisions_resolved.saturating_add(1);
            } else {
                report.cross_subject_collisions_resolved =
                    report.cross_subject_collisions_resolved.saturating_add(1);
            }
        }
    }
}

fn resolve_environment_collisions(
    scene: &mut PoseScene,
    capsules: &[CapsuleSegment],
    report: &mut PhysicsSolveReport,
) {
    let props = scene.props.clone();
    let ground_enabled = scene.ground_collision;
    for capsule in capsules {
        let mut start = scene.subjects[capsule.subject_index].joint_position(capsule.start_joint);
        let mut end = scene.subjects[capsule.subject_index].joint_position(capsule.end_joint);
        let mut modified = false;

        if ground_enabled {
            let floor_y = capsule.radius;
            if start.y < floor_y {
                start.y = floor_y;
                modified = true;
                report.environment_collisions_resolved =
                    report.environment_collisions_resolved.saturating_add(1);
            }
            if end.y < floor_y {
                end.y = floor_y;
                modified = true;
                report.environment_collisions_resolved =
                    report.environment_collisions_resolved.saturating_add(1);
            }
        }

        for prop in &props {
            let half = Vec3::new(
                prop.half_extents.x.abs(),
                prop.half_extents.y.abs(),
                prop.half_extents.z.abs(),
            );
            let min_bound = prop.center - half;
            let max_bound = prop.center + half;
            if let Some((push, parameter)) =
                capsule_aabb_push(start, end, capsule.radius, min_bound, max_bound)
            {
                start += push * (1.0 - parameter);
                end += push * parameter;
                modified = true;
                report.environment_collisions_resolved =
                    report.environment_collisions_resolved.saturating_add(1);
            }
        }

        if modified {
            scene.subjects[capsule.subject_index].set_joint_position(capsule.start_joint, start);
            scene.subjects[capsule.subject_index].set_joint_position(capsule.end_joint, end);
        }
    }
}

fn capsule_aabb_push(
    start: Vec3,
    end: Vec3,
    radius: f32,
    min_bound: Vec3,
    max_bound: Vec3,
) -> Option<(Vec3, f32)> {
    let (min_bound, max_bound) = (min_bound.min(max_bound), min_bound.max(max_bound));
    let (center_seg, center_param) =
        closest_point_on_segment((min_bound + max_bound) * 0.5, start, end);
    let candidates = [(start, 0.0f32), (end, 1.0f32), (center_seg, center_param)];
    let mut best_seg = center_seg;
    let mut best_param = center_param;
    let mut best_dist_sq = f32::INFINITY;
    for (mut seg_point, mut param) in candidates {
        for _ in 0..2 {
            let box_point = seg_point.clamp(min_bound, max_bound);
            let (next_seg, next_param) = closest_point_on_segment(box_point, start, end);
            seg_point = next_seg;
            param = next_param;
        }
        let box_point = seg_point.clamp(min_bound, max_bound);
        let dist_sq = (seg_point - box_point).length_squared();
        if dist_sq < best_dist_sq {
            best_dist_sq = dist_sq;
            best_seg = seg_point;
            best_param = param;
        }
    }
    let clamped_box = best_seg.clamp(min_bound, max_bound);
    let delta = best_seg - clamped_box;
    let distance = delta.length();
    if !distance.is_finite() || distance >= radius {
        return None;
    }
    if distance > 1.0e-5 {
        let normal = delta * (1.0 / distance);
        return Some((normal * (radius - distance), best_param));
    }
    let face_candidates = [
        (best_seg.x - min_bound.x, Vec3::new(-1.0, 0.0, 0.0)),
        (max_bound.x - best_seg.x, Vec3::new(1.0, 0.0, 0.0)),
        (best_seg.y - min_bound.y, Vec3::new(0.0, -1.0, 0.0)),
        (max_bound.y - best_seg.y, Vec3::new(0.0, 1.0, 0.0)),
        (best_seg.z - min_bound.z, Vec3::new(0.0, 0.0, -1.0)),
        (max_bound.z - best_seg.z, Vec3::new(0.0, 0.0, 1.0)),
    ];
    let mut min_face_depth = f32::INFINITY;
    let mut best_normal = Vec3::UNIT_Y;
    for (depth, normal) in face_candidates {
        if depth < min_face_depth {
            min_face_depth = depth;
            best_normal = normal;
        }
    }
    let push_distance = min_face_depth.max(0.0) + radius;
    Some((best_normal * push_distance, best_param))
}

fn measure_max_penetration(scene: &PoseScene, capsules: &[CapsuleSegment]) -> f32 {
    let mut max_penetration = 0.0f32;
    let count = capsules.len();
    for first_index in 0..count {
        for second_index in (first_index + 1)..count {
            let capsule_a = capsules[first_index];
            let capsule_b = capsules[second_index];
            if capsules_are_adjacent(capsule_a, capsule_b) {
                continue;
            }
            let start_a =
                scene.subjects[capsule_a.subject_index].joint_position(capsule_a.start_joint);
            let end_a = scene.subjects[capsule_a.subject_index].joint_position(capsule_a.end_joint);
            let start_b =
                scene.subjects[capsule_b.subject_index].joint_position(capsule_b.start_joint);
            let end_b = scene.subjects[capsule_b.subject_index].joint_position(capsule_b.end_joint);
            let closest = closest_points_between_segments(start_a, end_a, start_b, end_b);
            let min_distance = capsule_a.radius + capsule_b.radius;
            let distance = closest.distance_squared.sqrt();
            if distance < min_distance {
                max_penetration = max_penetration.max(min_distance - distance);
            }
        }
    }
    max_penetration
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamped_and_constructors_sanitize_non_finite_values() {
        let proportions = BodyProportions {
            height_scale: f32::NAN,
            shoulder_width_scale: f32::INFINITY,
            limb_thickness_scale: f32::NEG_INFINITY,
        }
        .clamped();
        assert_eq!(proportions, BodyProportions::default());

        let pin_nan = ContactPin::new(
            SkeletonJoint::FootLeft,
            ContactPinTarget::GroundPlane,
            f32::NAN,
        );
        assert_eq!(pin_nan.stiffness, ContactPin::default().stiffness);
        let pin_inf = ContactPin::new(
            SkeletonJoint::FootRight,
            ContactPinTarget::GroundPlane,
            f32::INFINITY,
        );
        assert_eq!(pin_inf.stiffness, ContactPin::default().stiffness);

        let drag_nan =
            JointDragTarget::new("subject_1", SkeletonJoint::HandRight, Vec3::ZERO, f32::NAN);
        assert_eq!(drag_nan.stiffness, JointDragTarget::default().stiffness);
        let drag_inf = JointDragTarget::new(
            "subject_1",
            SkeletonJoint::HandRight,
            Vec3::ZERO,
            f32::NEG_INFINITY,
        );
        assert_eq!(drag_inf.stiffness, JointDragTarget::default().stiffness);
    }

    #[test]
    fn pose_scene_validate_rejects_non_finite_fields() {
        let mut bad_root = PoseScene::default();
        bad_root.subjects[0].root_position.x = f32::NAN;
        assert_eq!(
            bad_root
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );

        let mut bad_yaw = PoseScene::default();
        bad_yaw.subjects[0].root_yaw_degrees = f32::INFINITY;
        assert_eq!(
            bad_yaw
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );

        let mut bad_proportions = PoseScene::default();
        bad_proportions.subjects[0].proportions.height_scale = f32::NAN;
        assert_eq!(
            bad_proportions
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );

        let mut bad_joint = PoseScene::default();
        bad_joint.subjects[0].joint_positions[0].y = f32::NEG_INFINITY;
        assert_eq!(
            bad_joint
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );

        let mut bad_pin_stiffness = PoseScene::default();
        bad_pin_stiffness.subjects[0].pins.push(ContactPin {
            joint: SkeletonJoint::FootLeft,
            target: ContactPinTarget::GroundPlane,
            stiffness: f32::NAN,
        });
        assert_eq!(
            bad_pin_stiffness
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );

        let mut bad_pin_target = PoseScene::default();
        bad_pin_target.subjects[0].pins.push(ContactPin {
            joint: SkeletonJoint::HandLeft,
            target: ContactPinTarget::WorldPoint {
                position: Vec3::new(0.0, f32::INFINITY, 0.0),
            },
            stiffness: 0.9,
        });
        assert_eq!(
            bad_pin_target
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );

        let mut bad_prop = PoseScene::default();
        bad_prop.props.push(SceneProp {
            center: Vec3::new(f32::NAN, 0.25, 0.0),
            ..SceneProp::default()
        });
        assert_eq!(
            bad_prop
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );

        let mut valid_scene = PoseScene::default();
        let bad_drag = JointDragTarget {
            world_target: Vec3::new(0.0, f32::NAN, 0.0),
            ..JointDragTarget::default()
        };
        assert_eq!(
            solve_pose_scene(&mut valid_scene, Some(&bad_drag))
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );
    }
}
