// SPDX-License-Identifier: LicenseRef-Headshot-Runtime AND ISC
// Copyright (c) 2026 itsloopyo
// Copyright (c) 2021 Michael Welter <michael@welter-4d.de> (the parts from opentrack's
// tracker-neuralnet; ISC, see THIRD-PARTY-NOTICES.md)

//! Quaternions and the yaw-pitch-roll convention, in single precision.

use std::ops::{Mul, Neg};

use serde::{Deserialize, Serialize};

use crate::fmath;

/// (w, x, y, z).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quat {
    pub w: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Magnitude below which an axis or quaternion counts as degenerate.
const EPSILON: f32 = 1e-7;

impl Quat {
    pub const IDENTITY: Quat = Quat { w: 1.0, x: 0.0, y: 0.0, z: 0.0 };

    pub const fn new(w: f32, x: f32, y: f32, z: f32) -> Quat {
        Quat { w, x, y, z }
    }

    pub fn from_axis_angle(angle: f32, ax: f32, ay: f32, az: f32) -> Quat {
        let half = angle / 2.0;
        let s = fmath::sin(half);
        let len = (ax * ax + ay * ay + az * az).sqrt();
        if len < EPSILON {
            Quat::IDENTITY
        } else {
            Quat::new(fmath::cos(half), ax / len * s, ay / len * s, az / len * s)
        }
    }

    /// The inverse of a unit quaternion.
    pub fn inverse(self) -> Quat {
        Quat::new(self.w, -self.x, -self.y, -self.z)
    }

    pub fn dot(self, o: Quat) -> f32 {
        self.w * o.w + self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub fn normalize(self) -> Quat {
        let len = self.length();
        if len < EPSILON {
            Quat::IDENTITY
        } else {
            Quat::new(self.w / len, self.x / len, self.y / len, self.z / len)
        }
    }

    pub fn is_finite(self) -> bool {
        self.w.is_finite() && self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// Rotation angle in radians, 0 to pi.
    pub fn angle(self) -> f32 {
        // The vector part keeps tiny rotations after the scalar has rounded to one.
        let sin_half = (self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        2.0 * fmath::atan2(sin_half, self.w.abs())
    }

    /// Unit rotation axis, taken in the positive hemisphere.
    pub fn axis(self) -> [f32; 3] {
        let sign = if self.w < 0.0 { -1.0 } else { 1.0 };
        let (qx, qy, qz) = (self.x * sign, self.y * sign, self.z * sign);
        let sin_half = (qx * qx + qy * qy + qz * qz).sqrt();
        if sin_half < EPSILON {
            [0.0, 1.0, 0.0]
        } else {
            [qx / sin_half, qy / sin_half, qz / sin_half]
        }
    }

    /// The rotation of a 3x3 rotation matrix, column-major as [`Quat::to_rotation_matrix`]
    /// gives it. Each branch divides by a term that is large in it, so that no turn divides by
    /// a number near nothing.
    pub fn from_rotation_matrix(m: [f32; 9]) -> Quat {
        let [m00, m10, m20, m01, m11, m21, m02, m12, m22] = m;
        let q = if m00 + m11 + m22 > 0.0 {
            let s = (1.0 + m00 + m11 + m22).sqrt() * 2.0;
            Quat::new(s / 4.0, (m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s)
        } else if m00 > m11 && m00 > m22 {
            let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
            Quat::new((m21 - m12) / s, s / 4.0, (m01 + m10) / s, (m02 + m20) / s)
        } else if m11 > m22 {
            let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
            Quat::new((m02 - m20) / s, (m01 + m10) / s, s / 4.0, (m12 + m21) / s)
        } else {
            let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
            Quat::new((m10 - m01) / s, (m02 + m20) / s, (m12 + m21) / s, s / 4.0)
        };
        q.normalize()
    }

    /// 3x3 rotation matrix, column-major: m[col * 3 + row].
    pub fn to_rotation_matrix(self) -> [f32; 9] {
        let Quat { w, x, y, z } = self;
        let (xx, yy, zz) = (x * x, y * y, z * z);
        let (xy, xz, yz) = (x * y, x * z, y * z);
        let (wx, wy, wz) = (w * x, w * y, w * z);
        [
            1.0 - 2.0 * (yy + zz),
            2.0 * (xy + wz),
            2.0 * (xz - wy),
            2.0 * (xy - wz),
            1.0 - 2.0 * (xx + zz),
            2.0 * (yz + wx),
            2.0 * (xz + wy),
            2.0 * (yz - wx),
            1.0 - 2.0 * (xx + yy),
        ]
    }
}

impl Mul for Quat {
    type Output = Quat;
    /// Hamilton product.
    fn mul(self, o: Quat) -> Quat {
        Quat::new(
            self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        )
    }
}

impl Neg for Quat {
    type Output = Quat;
    fn neg(self) -> Quat {
        Quat::new(-self.w, -self.x, -self.y, -self.z)
    }
}

/// Spherical interpolation along the shortest path; t = 0 gives q0.
pub fn slerp(q0: Quat, q1: Quat, t: f32) -> Quat {
    let mut dot = q0.dot(q1);
    let target = if dot < 0.0 {
        dot = -dot;
        -q1
    } else {
        q1
    };
    if dot > 0.9995 {
        return Quat::new(
            q0.w + t * (target.w - q0.w),
            q0.x + t * (target.x - q0.x),
            q0.y + t * (target.y - q0.y),
            q0.z + t * (target.z - q0.z),
        )
        .normalize();
    }
    let theta0 = fmath::acos(dot.clamp(-1.0, 1.0));
    let theta = theta0 * t;
    let (sin_theta, sin_theta0) = (fmath::sin(theta), fmath::sin(theta0));
    let s0 = fmath::cos(theta) - dot * sin_theta / sin_theta0;
    let s1 = sin_theta / sin_theta0;
    Quat::new(
        s0 * q0.w + s1 * target.w,
        s0 * q0.x + s1 * target.x,
        s0 * q0.y + s1 * target.y,
        s0 * q0.z + s1 * target.z,
    )
    .normalize()
}

/// Intrinsic Y-X-Z (yaw, pitch, roll) in degrees, the OpenTrack convention:
/// M = Ry(yaw) * Rx(pitch) * Rz(-roll). Pitch is head-relative with respect to roll.
pub fn to_euler_yxz(q: Quat) -> (f64, f64, f64) {
    let m = q.to_rotation_matrix();
    let sin_pitch = -(m[7] as f64);
    let (x, y, z);
    if sin_pitch.abs() >= 0.99999 {
        // Pitch at +-90 degrees: only yaw +- roll is observable, so roll is set to zero.
        x = sin_pitch.signum() * std::f64::consts::FRAC_PI_2;
        z = 0.0;
        y = (-(m[2] as f64)).atan2(m[0] as f64);
    } else {
        x = sin_pitch.asin();
        y = (m[6] as f64).atan2(m[8] as f64);
        z = (m[1] as f64).atan2(m[4] as f64);
    }
    (y.to_degrees(), x.to_degrees(), -z.to_degrees())
}

/// The inverse of [`to_euler_yxz`].
pub fn from_euler_yxz(yaw: f64, pitch: f64, roll: f64) -> Quat {
    let hy = (yaw.to_radians() / 2.0) as f32;
    let hx = (pitch.to_radians() / 2.0) as f32;
    let hz = (-roll.to_radians() / 2.0) as f32;
    let (cy, sy) = (fmath::cos(hy), fmath::sin(hy));
    let (cx, sx) = (fmath::cos(hx), fmath::sin(hx));
    let (cz, sz) = (fmath::cos(hz), fmath::sin(hz));
    Quat::new(
        cy * cx * cz + sy * sx * sz,
        cy * sx * cz + sy * cx * sz,
        sy * cx * cz - cy * sx * sz,
        cy * cx * sz - sy * sx * cz,
    )
    .normalize()
}

/// 1 away from the YXZ pitch pole, fading linearly to 0 between sin|pitch| 0.90 (about 64
/// degrees) and 0.985 (about 80), so corrections made in Euler space can be blended out
/// before the decomposition goes singular.
pub fn yxz_pole_fade(q: Quat) -> f64 {
    const START: f64 = 0.90;
    const END: f64 = 0.985;
    let n = q.normalize();
    let sin_pitch = (2.0 * (n.w * n.x - n.y * n.z) as f64).abs();
    ((END - sin_pitch) / (END - START)).clamp(0.0, 1.0)
}

/// The smallest rotation taking direction a to direction b: normalize([1 + a.b, a x b]).
/// The same as opentrack neuralnet's rotation_from_two_vectors. A zero-length or
/// non-finite input gives the identity.
pub fn rotation_from_two_vectors(a: [f32; 3], b: [f32; 3]) -> Quat {
    let al = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    let bl = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
    if al < 1e-9 || bl < 1e-9 || !al.is_finite() || !bl.is_finite() {
        return Quat::IDENTITY;
    }
    let (ax, ay, az) = (a[0] / al, a[1] / al, a[2] / al);
    let (bx, by, bz) = (b[0] / bl, b[1] / bl, b[2] / bl);
    let w = 1.0 + ax * bx + ay * by + az * bz;
    if w < 1e-6 {
        // Opposite directions: half a turn about any axis perpendicular to a.
        return if ax.abs() < 0.9 { Quat::new(0.0, 0.0, az, -ay).normalize() } else { Quat::new(0.0, -az, 0.0, ax).normalize() };
    }
    Quat::new(w, ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx).normalize()
}

/// Rotation between two unit quaternions in degrees; |dot| folds the double cover.
pub fn geodesic_deg(a: Quat, b: Quat) -> f64 {
    (2.0 * (a.dot(b).abs().clamp(0.0, 1.0) as f64).acos()).to_degrees()
}

/// An angle in degrees wrapped to [-180, 180].
pub fn wrap_deg(a: f64) -> f64 {
    let mut r = a % 360.0;
    if r > 180.0 {
        r -= 360.0;
    }
    if r < -180.0 {
        r += 360.0;
    }
    r
}
