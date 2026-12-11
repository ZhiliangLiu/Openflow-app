use std::ops::{Add, AddAssign, Mul, Neg, Sub, SubAssign};

use serde::{Deserialize, Serialize};

const EPSILON: f32 = 1.0e-6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn distance(self, other: Self) -> f32 {
        Self::new(self.x - other.x, self.y - other.y).length()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    pub const UNIT_X: Self = Self {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    pub const UNIT_Y: Self = Self {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    pub const UNIT_Z: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Self) -> Self {
        Self {
            x: self.y * other.z - self.z * other.y,
            y: self.z * other.x - self.x * other.z,
            z: self.x * other.y - self.y * other.x,
        }
    }

    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    pub fn normalize_or_zero(self) -> Self {
        let magnitude = self.length();
        if magnitude.is_finite() && magnitude > EPSILON {
            self * (1.0 / magnitude)
        } else {
            Self::ZERO
        }
    }

    pub fn normalize_or(self, fallback: Self) -> Self {
        let magnitude = self.length();
        if magnitude.is_finite() && magnitude > EPSILON {
            self * (1.0 / magnitude)
        } else {
            fallback
        }
    }

    pub fn lerp(self, other: Self, factor: f32) -> Self {
        self + (other - self) * factor
    }

    pub fn min(self, other: Self) -> Self {
        Self::new(
            self.x.min(other.x),
            self.y.min(other.y),
            self.z.min(other.z),
        )
    }

    pub fn max(self, other: Self) -> Self {
        Self::new(
            self.x.max(other.x),
            self.y.max(other.y),
            self.z.max(other.z),
        )
    }

    pub fn clamp(self, minimum: Self, maximum: Self) -> Self {
        Self::new(
            clamp_f32(self.x, minimum.x, maximum.x),
            clamp_f32(self.y, minimum.y, maximum.y),
            clamp_f32(self.z, minimum.z, maximum.z),
        )
    }
}

impl Add for Vec3 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl AddAssign for Vec3 {
    fn add_assign(&mut self, rhs: Self) {
        self.x += rhs.x;
        self.y += rhs.y;
        self.z += rhs.z;
    }
}

impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl SubAssign for Vec3 {
    fn sub_assign(&mut self, rhs: Self) {
        self.x -= rhs.x;
        self.y -= rhs.y;
        self.z -= rhs.z;
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;

    fn mul(self, scalar: f32) -> Self::Output {
        Self::new(self.x * scalar, self.y * scalar, self.z * scalar)
    }
}

impl Neg for Vec3 {
    type Output = Self;

    fn neg(self) -> Self::Output {
        Self::new(-self.x, -self.y, -self.z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    pub fn from_axis_angle(axis: Vec3, radians: f32) -> Self {
        let normalized_axis = axis.normalize_or(Vec3::UNIT_Y);
        let half_angle = radians * 0.5;
        let (sine, cosine) = half_angle.sin_cos();
        Self::new(
            normalized_axis.x * sine,
            normalized_axis.y * sine,
            normalized_axis.z * sine,
            cosine,
        )
        .normalize()
    }

    pub fn from_euler_xyz_degrees(degrees: Vec3) -> Self {
        let rotation_x = Self::from_axis_angle(Vec3::UNIT_X, degrees.x.to_radians());
        let rotation_y = Self::from_axis_angle(Vec3::UNIT_Y, degrees.y.to_radians());
        let rotation_z = Self::from_axis_angle(Vec3::UNIT_Z, degrees.z.to_radians());
        rotation_z
            .mul_quat(rotation_y)
            .mul_quat(rotation_x)
            .normalize()
    }

    pub fn from_rotation_arc(from: Vec3, to: Vec3) -> Self {
        let start = from.normalize_or(Vec3::UNIT_Y);
        let end = to.normalize_or(Vec3::UNIT_Y);
        let dot_product = start.dot(end).clamp(-1.0, 1.0);
        if dot_product > 1.0 - EPSILON {
            return Self::IDENTITY;
        }
        if dot_product < -1.0 + EPSILON {
            let orthogonal = if start.x.abs() < 0.9 {
                Vec3::UNIT_X
            } else {
                Vec3::UNIT_Z
            };
            let axis = start.cross(orthogonal).normalize_or(Vec3::UNIT_X);
            return Self::from_axis_angle(axis, std::f32::consts::PI);
        }
        let cross = start.cross(end);
        let w = 1.0 + dot_product;
        Self::new(cross.x, cross.y, cross.z, w).normalize()
    }

    pub fn normalize(self) -> Self {
        let magnitude =
            (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if magnitude.is_finite() && magnitude > EPSILON {
            let inverse = 1.0 / magnitude;
            Self::new(
                self.x * inverse,
                self.y * inverse,
                self.z * inverse,
                self.w * inverse,
            )
        } else {
            Self::IDENTITY
        }
    }

    pub fn conjugate(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }

    pub fn mul_quat(self, rhs: Self) -> Self {
        Self::new(
            self.w * rhs.x + self.x * rhs.w + self.y * rhs.z - self.z * rhs.y,
            self.w * rhs.y - self.x * rhs.z + self.y * rhs.w + self.z * rhs.x,
            self.w * rhs.z + self.x * rhs.y - self.y * rhs.x + self.z * rhs.w,
            self.w * rhs.w - self.x * rhs.x - self.y * rhs.y - self.z * rhs.z,
        )
    }

    pub fn rotate_vec3(self, vector: Vec3) -> Vec3 {
        let imaginary = Vec3::new(self.x, self.y, self.z);
        let two_cross = imaginary.cross(vector) * 2.0;
        vector + two_cross * self.w + imaginary.cross(two_cross)
    }

    pub fn decompose_swing_twist(self, twist_axis: Vec3) -> (Self, Self) {
        let normalized_axis = twist_axis.normalize_or(Vec3::UNIT_Y);
        let imaginary = Vec3::new(self.x, self.y, self.z);
        let projected = normalized_axis * imaginary.dot(normalized_axis);
        let twist = Self::new(projected.x, projected.y, projected.z, self.w).normalize();
        let swing = self.mul_quat(twist.conjugate()).normalize();
        (swing, twist)
    }

    pub fn clamp_swing_twist(
        self,
        twist_axis: Vec3,
        max_swing_radians: f32,
        min_twist_radians: f32,
        max_twist_radians: f32,
    ) -> Self {
        let normalized_self = if self.w < 0.0 {
            Self::new(-self.x, -self.y, -self.z, -self.w)
        } else {
            self
        }
        .normalize();
        let (swing, twist) = normalized_self.decompose_swing_twist(twist_axis);
        let clamped_swing = clamp_quaternion_angle(swing, max_swing_radians);
        let twist_angle = signed_axis_angle(twist, twist_axis);
        let clamped_twist_angle = clamp_f32(twist_angle, min_twist_radians, max_twist_radians);
        let clamped_twist = Self::from_axis_angle(twist_axis, clamped_twist_angle);
        clamped_swing.mul_quat(clamped_twist).normalize()
    }
}

fn clamp_f32(value: f32, bound_a: f32, bound_b: f32) -> f32 {
    if value.is_nan() || bound_a.is_nan() || bound_b.is_nan() {
        return value;
    }
    let low = bound_a.min(bound_b);
    let high = bound_a.max(bound_b);
    value.clamp(low, high)
}

fn clamp_quaternion_angle(quaternion: Quat, max_radians: f32) -> Quat {
    let normalized = if quaternion.w < 0.0 {
        Quat::new(-quaternion.x, -quaternion.y, -quaternion.z, -quaternion.w)
    } else {
        quaternion
    }
    .normalize();
    let angle = 2.0 * normalized.w.clamp(-1.0, 1.0).acos();
    if angle <= max_radians || angle <= EPSILON {
        return normalized;
    }
    let axis = Vec3::new(normalized.x, normalized.y, normalized.z).normalize_or(Vec3::UNIT_X);
    Quat::from_axis_angle(axis, max_radians)
}

fn signed_axis_angle(quaternion: Quat, axis: Vec3) -> f32 {
    let normalized = if quaternion.w < 0.0 {
        Quat::new(-quaternion.x, -quaternion.y, -quaternion.z, -quaternion.w)
    } else {
        quaternion
    }
    .normalize();
    let imaginary = Vec3::new(normalized.x, normalized.y, normalized.z);
    let sine = imaginary.length();
    let angle = 2.0 * sine.atan2(normalized.w);
    if imaginary.dot(axis) < 0.0 {
        -angle
    } else {
        angle
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct SegmentClosestPoints {
    pub point_a: Vec3,
    pub point_b: Vec3,
    pub parameter_a: f32,
    pub parameter_b: f32,
    pub distance_squared: f32,
}

pub fn closest_points_between_segments(
    start_a: Vec3,
    end_a: Vec3,
    start_b: Vec3,
    end_b: Vec3,
) -> SegmentClosestPoints {
    let direction_a = end_a - start_a;
    let direction_b = end_b - start_b;
    let offset = start_a - start_b;
    let squared_a = direction_a.dot(direction_a);
    let squared_b = direction_b.dot(direction_b);
    let offset_dot_b = direction_b.dot(offset);

    let (parameter_a, parameter_b) = if squared_a <= EPSILON && squared_b <= EPSILON {
        (0.0, 0.0)
    } else if squared_a <= EPSILON {
        (0.0, (offset_dot_b / squared_b).clamp(0.0, 1.0))
    } else {
        let offset_dot_a = direction_a.dot(offset);
        if squared_b <= EPSILON {
            ((-offset_dot_a / squared_a).clamp(0.0, 1.0), 0.0)
        } else {
            let dot_ab = direction_a.dot(direction_b);
            let denominator = squared_a * squared_b - dot_ab * dot_ab;
            let mut param_a = if denominator.abs() > EPSILON {
                ((dot_ab * offset_dot_b - offset_dot_a * squared_b) / denominator).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut param_b = (dot_ab * param_a + offset_dot_b) / squared_b;
            if param_b < 0.0 {
                param_b = 0.0;
                param_a = (-offset_dot_a / squared_a).clamp(0.0, 1.0);
            } else if param_b > 1.0 {
                param_b = 1.0;
                param_a = ((dot_ab - offset_dot_a) / squared_a).clamp(0.0, 1.0);
            }
            (param_a, param_b)
        }
    };

    let point_a = start_a + direction_a * parameter_a;
    let point_b = start_b + direction_b * parameter_b;
    SegmentClosestPoints {
        point_a,
        point_b,
        parameter_a,
        parameter_b,
        distance_squared: (point_a - point_b).length_squared(),
    }
}

pub fn closest_point_on_segment(point: Vec3, start: Vec3, end: Vec3) -> (Vec3, f32) {
    let segment = end - start;
    let length_squared = segment.length_squared();
    if length_squared <= EPSILON {
        return (start, 0.0);
    }
    let parameter = ((point - start).dot(segment) / length_squared).clamp(0.0, 1.0);
    (start + segment * parameter, parameter)
}
