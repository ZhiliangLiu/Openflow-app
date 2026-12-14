use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::{SceneError, SceneErrorCode};
use crate::math::Vec3;
use crate::wgpu_renderer::WgpuPoseBackend;

const MAX_PREVIEW_DIMENSION: u32 = 1920;
const MAX_PREVIEW_PIXELS: usize = 2_073_600;
const MAX_IN_FLIGHT_READBACKS: usize = 2;
const MAX_STAGING_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SceneConfig {
    pub max_in_flight_readbacks: usize,
    pub max_staging_bytes: usize,
}

impl SceneConfig {
    pub fn new() -> Self {
        Self {
            max_in_flight_readbacks: MAX_IN_FLIGHT_READBACKS,
            max_staging_bytes: MAX_STAGING_BYTES,
        }
    }

    pub fn effective_in_flight_limit(&self) -> usize {
        if self.max_in_flight_readbacks == 0 {
            MAX_IN_FLIGHT_READBACKS
        } else {
            self.max_in_flight_readbacks
        }
    }

    pub fn effective_staging_limit(&self) -> usize {
        if self.max_staging_bytes == 0 {
            MAX_STAGING_BYTES
        } else {
            self.max_staging_bytes
        }
    }
}

#[derive(Deserialize)]
struct RawPreviewSize {
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawPreviewSize")]
pub struct PreviewSize {
    width: u32,
    height: u32,
}

impl TryFrom<RawPreviewSize> for PreviewSize {
    type Error = SceneError;

    fn try_from(raw: RawPreviewSize) -> Result<Self, Self::Error> {
        Self::new(raw.width, raw.height)
    }
}

impl Default for PreviewSize {
    fn default() -> Self {
        Self {
            width: 1,
            height: 1,
        }
    }
}

impl PreviewSize {
    pub fn new(width: u32, height: u32) -> Result<Self, SceneError> {
        if width == 0
            || height == 0
            || width > MAX_PREVIEW_DIMENSION
            || height > MAX_PREVIEW_DIMENSION
        {
            return Err(SceneError::new(
                SceneErrorCode::InvalidSize,
                "preview dimensions must be within 1..=1920",
            ));
        }
        let pixel_count = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| {
                SceneError::new(SceneErrorCode::InvalidSize, "preview pixel count overflow")
            })?;
        if pixel_count > MAX_PREVIEW_PIXELS {
            return Err(SceneError::new(
                SceneErrorCode::InvalidSize,
                "preview pixel count exceeds 2,073,600",
            ));
        }
        Ok(Self { width, height })
    }

    pub fn width(self) -> u32 {
        self.width
    }

    pub fn height(self) -> u32 {
        self.height
    }

    pub fn byte_len(self) -> Result<usize, SceneError> {
        let pixels = (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or_else(|| SceneError::new(SceneErrorCode::InvalidSize, "pixel count overflow"))?;
        pixels
            .checked_mul(4)
            .ok_or_else(|| SceneError::new(SceneErrorCode::InvalidSize, "byte count overflow"))
    }

    pub fn scaled(self, factor: f32) -> Result<Self, SceneError> {
        if !factor.is_finite() {
            return Err(SceneError::new(
                SceneErrorCode::InvalidSize,
                "preview scale factor must be finite",
            ));
        }
        let clamped = factor.clamp(0.25, 1.0);
        let scaled_width = ((self.width as f32) * clamped).round().max(1.0) as u32;
        let scaled_height = ((self.height as f32) * clamped).round().max(1.0) as u32;
        Self::new(scaled_width, scaled_height)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PreviewQuality {
    Interactive,
    #[default]
    Final,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewFrame {
    size: PreviewSize,
    rgba8: Arc<[u8]>,
}

impl Default for PreviewFrame {
    fn default() -> Self {
        Self {
            size: PreviewSize::default(),
            rgba8: Arc::from(vec![0u8, 0, 0, 0]),
        }
    }
}

impl PreviewFrame {
    pub fn from_rgba8(size: PreviewSize, rgba8: Vec<u8>) -> Result<Self, SceneError> {
        let expected_bytes = size.byte_len()?;
        if rgba8.len() != expected_bytes {
            return Err(SceneError::new(
                SceneErrorCode::ReadbackFailed,
                "rgba8 buffer length does not match preview size",
            ));
        }
        Ok(Self {
            size,
            rgba8: Arc::from(rgba8),
        })
    }

    pub fn size(&self) -> PreviewSize {
        self.size
    }

    pub fn rgba8(&self) -> &[u8] {
        &self.rgba8
    }

    pub fn shared_rgba8(&self) -> Arc<[u8]> {
        Arc::clone(&self.rgba8)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrbitCamera {
    azimuth_degrees: f32,
    elevation_degrees: f32,
    distance: f32,
    target: Vec3,
    fov_degrees: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            azimuth_degrees: 0.0,
            elevation_degrees: 12.0,
            distance: 3.4,
            target: Vec3::new(0.0, 0.95, 0.0),
            fov_degrees: 42.0,
        }
    }
}

impl OrbitCamera {
    pub fn new(azimuth: f32, elevation: f32, distance: f32) -> Self {
        let defaults = Self::default();
        Self {
            azimuth_degrees: normalize_azimuth(azimuth),
            elevation_degrees: if elevation.is_finite() {
                elevation.clamp(-85.0, 85.0)
            } else {
                defaults.elevation_degrees
            },
            distance: if distance.is_finite() {
                distance.clamp(0.8, 16.0)
            } else {
                defaults.distance
            },
            ..defaults
        }
    }

    pub fn with_target(mut self, target: Vec3) -> Self {
        if target.x.is_finite() && target.y.is_finite() && target.z.is_finite() {
            self.target = target;
        }
        self
    }

    pub fn with_fov_degrees(mut self, fov_degrees: f32) -> Self {
        if fov_degrees.is_finite() {
            self.fov_degrees = fov_degrees.clamp(18.0, 110.0);
        }
        self
    }

    pub fn azimuth_degrees(self) -> f32 {
        self.azimuth_degrees
    }

    pub fn elevation_degrees(self) -> f32 {
        self.elevation_degrees
    }

    pub fn distance(self) -> f32 {
        self.distance
    }

    pub fn target(self) -> Vec3 {
        self.target
    }

    pub fn fov_degrees(self) -> f32 {
        self.fov_degrees
    }

    pub fn orbit_by(self, delta_azimuth: f32, delta_elevation: f32) -> Self {
        let azimuth_sum = self.azimuth_degrees + delta_azimuth;
        let azimuth_degrees = if azimuth_sum.is_finite() {
            normalize_azimuth(azimuth_sum)
        } else {
            self.azimuth_degrees
        };
        let elevation_sum = self.elevation_degrees + delta_elevation;
        let elevation_degrees = if elevation_sum.is_finite() {
            elevation_sum.clamp(-85.0, 85.0)
        } else {
            self.elevation_degrees
        };
        Self {
            azimuth_degrees,
            elevation_degrees,
            ..self
        }
    }

    pub fn zoom_by(self, delta_distance: f32) -> Self {
        let distance_sum = self.distance + delta_distance;
        let distance = if distance_sum.is_finite() {
            distance_sum.clamp(0.8, 16.0)
        } else {
            self.distance
        };
        Self { distance, ..self }
    }

    pub fn position(self) -> Vec3 {
        let azimuth_radians = self.azimuth_degrees.to_radians();
        let elevation_radians = self.elevation_degrees.to_radians();
        let horizontal = self.distance * elevation_radians.cos();
        let offset = Vec3::new(
            horizontal * azimuth_radians.sin(),
            self.distance * elevation_radians.sin(),
            horizontal * azimuth_radians.cos(),
        );
        self.target + offset
    }

    pub fn validate(self) -> Result<Self, SceneError> {
        if !self.azimuth_degrees.is_finite()
            || !self.elevation_degrees.is_finite()
            || !self.distance.is_finite()
            || !self.fov_degrees.is_finite()
            || !self.target.x.is_finite()
            || !self.target.y.is_finite()
            || !self.target.z.is_finite()
        {
            return Err(SceneError::new(
                SceneErrorCode::InvalidPose,
                "orbit camera parameters must be finite",
            ));
        }
        Ok(Self {
            azimuth_degrees: normalize_azimuth(self.azimuth_degrees),
            elevation_degrees: self.elevation_degrees.clamp(-85.0, 85.0),
            distance: self.distance.clamp(0.8, 16.0),
            target: self.target,
            fov_degrees: self.fov_degrees.clamp(18.0, 110.0),
        })
    }

    pub fn basis(self) -> (Vec3, Vec3, Vec3) {
        let eye = self.position();
        let forward = (self.target - eye).normalize_or(Vec3::new(0.0, 0.0, -1.0));
        let right = forward.cross(Vec3::UNIT_Y).normalize_or(Vec3::UNIT_X);
        let up = right.cross(forward).normalize_or(Vec3::UNIT_Y);
        (right, up, forward)
    }
}

fn normalize_azimuth(degrees: f32) -> f32 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let mut normalized = (degrees + 180.0).rem_euclid(360.0) - 180.0;
    if normalized <= -180.0 {
        normalized += 360.0;
    }
    normalized
}

#[derive(Clone, Debug)]
pub struct SceneContext {
    config: SceneConfig,
    in_flight: Arc<AtomicUsize>,
    staging_bytes: Arc<AtomicUsize>,
    wgpu_backend: Arc<tokio::sync::OnceCell<Option<Arc<WgpuPoseBackend>>>>,
}

impl SceneContext {
    pub async fn new(config: SceneConfig) -> Result<Self, SceneError> {
        Ok(Self::new_sync(config))
    }

    pub fn new_sync(config: SceneConfig) -> Self {
        Self {
            config,
            in_flight: Arc::new(AtomicUsize::new(0)),
            staging_bytes: Arc::new(AtomicUsize::new(0)),
            wgpu_backend: Arc::new(tokio::sync::OnceCell::new()),
        }
    }

    pub(crate) async fn wgpu_backend(&self) -> Option<Arc<WgpuPoseBackend>> {
        self.wgpu_backend
            .get_or_init(|| async { WgpuPoseBackend::try_new().await.map(Arc::new) })
            .await
            .clone()
    }

    pub fn has_wgpu_backend(&self) -> bool {
        self.wgpu_backend_name().is_some()
    }

    pub fn wgpu_backend_name(&self) -> Option<&str> {
        self.wgpu_backend
            .get()
            .and_then(|backend| backend.as_ref())
            .map(|backend| backend.backend_name())
    }

    pub(crate) fn acquire_readback_slot(&self, bytes: usize) -> Result<ReadbackLease, SceneError> {
        let in_flight_limit = self.config.effective_in_flight_limit();
        let staging_limit = self.config.effective_staging_limit();
        let previous_slots = self.in_flight.fetch_add(1, Ordering::AcqRel);
        if previous_slots >= in_flight_limit {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return Err(SceneError::new(
                SceneErrorCode::PreviewBusy,
                "scene preview readback queue is full",
            ));
        }
        let previous_bytes = self.staging_bytes.fetch_add(bytes, Ordering::AcqRel);
        if previous_bytes.saturating_add(bytes) > staging_limit {
            self.staging_bytes.fetch_sub(bytes, Ordering::AcqRel);
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return Err(SceneError::new(
                SceneErrorCode::OutOfMemory,
                "scene staging buffer budget exceeded",
            ));
        }
        Ok(ReadbackLease {
            in_flight: Arc::clone(&self.in_flight),
            staging_bytes: Arc::clone(&self.staging_bytes),
            bytes,
        })
    }
}

pub(crate) struct ReadbackLease {
    in_flight: Arc<AtomicUsize>,
    staging_bytes: Arc<AtomicUsize>,
    bytes: usize,
}

impl Drop for ReadbackLease {
    fn drop(&mut self) {
        self.staging_bytes.fetch_sub(self.bytes, Ordering::AcqRel);
        self.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_camera_with_target_ignores_non_finite_coordinates() {
        let base = OrbitCamera::default();
        let unchanged_nan = base.with_target(Vec3::new(f32::NAN, 1.0, 0.0));
        assert_eq!(unchanged_nan.target(), base.target());
        let unchanged_inf = base.with_target(Vec3::new(0.0, f32::INFINITY, 0.0));
        assert_eq!(unchanged_inf.target(), base.target());
        let updated = base.with_target(Vec3::new(1.0, 1.5, -0.5));
        assert_eq!(updated.target(), Vec3::new(1.0, 1.5, -0.5));
    }

    #[test]
    fn orbit_camera_validate_rejects_non_finite_fields() {
        let invalid_fov = OrbitCamera {
            fov_degrees: f32::NAN,
            ..OrbitCamera::default()
        };
        assert_eq!(
            invalid_fov
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );
        let invalid_target = OrbitCamera {
            target: Vec3::new(0.0, 0.0, f32::NEG_INFINITY),
            ..OrbitCamera::default()
        };
        assert_eq!(
            invalid_target
                .validate()
                .expect_err("expected validation error")
                .code(),
            SceneErrorCode::InvalidPose
        );
    }
}
