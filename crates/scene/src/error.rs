use std::fmt;

use thiserror::Error;
use types::{AppError, ErrorCode};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SceneErrorCode {
    GpuUnavailable,
    ShaderFailed,
    InvalidImage,
    OutOfMemory,
    ReadbackFailed,
    InvalidSize,
    PreviewBusy,
    Cancelled,
    InvalidPose,
    SubjectLimitExceeded,
}

impl SceneErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GpuUnavailable => "scene.gpu_unavailable",
            Self::ShaderFailed => "scene.shader_failed",
            Self::InvalidImage => "scene.invalid_image",
            Self::OutOfMemory => "scene.out_of_memory",
            Self::ReadbackFailed => "scene.readback_failed",
            Self::InvalidSize => "scene.invalid_size",
            Self::PreviewBusy => "scene.preview_busy",
            Self::Cancelled => "scene.cancelled",
            Self::InvalidPose => "scene.invalid_pose",
            Self::SubjectLimitExceeded => "scene.subject_limit_exceeded",
        }
    }
}

impl fmt::Display for SceneErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Error)]
#[error("{code}: {detail}")]
pub struct SceneError {
    code: SceneErrorCode,
    detail: String,
}

impl SceneError {
    pub fn new(code: SceneErrorCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    pub fn code(&self) -> SceneErrorCode {
        self.code
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl From<SceneError> for AppError {
    fn from(error: SceneError) -> Self {
        AppError::builder(ErrorCode::from_static(error.code.as_str()))
            .external_message(&error.detail)
            .build()
    }
}
