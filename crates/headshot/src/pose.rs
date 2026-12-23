// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use crate::quat::{self, Quat};

/// A head pose: position in centimetres, rotation in degrees with the quaternion as the
/// source of truth, and the camera capture time of the frame it came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub quat: Quat,
    pub capture_ns: i64,
}

impl Pose {
    pub const ZERO: Pose = Pose { x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, pitch: 0.0, roll: 0.0, quat: Quat::IDENTITY, capture_ns: 0 };

    /// The pose relative to `other`: positions and angles subtracted, rotation lhs * rhs^-1.
    /// The capture time stays this pose's.
    pub fn minus(&self, other: &Pose) -> Pose {
        Pose {
            x: self.x - other.x,
            y: self.y - other.y,
            z: self.z - other.z,
            yaw: self.yaw - other.yaw,
            pitch: self.pitch - other.pitch,
            roll: self.roll - other.roll,
            quat: self.quat * other.quat.inverse(),
            capture_ns: self.capture_ns,
        }
    }

    /// The Euler angles re-derived from the quaternion.
    pub fn with_euler_from_quat(mut self) -> Pose {
        (self.yaw, self.pitch, self.roll) = quat::to_euler_yxz(self.quat);
        self
    }

    /// Moves the origin from the head's centre to between the eyes: T + R * e with e
    /// head-local (X right, Y up, Z out the back of the head), so turning the head moves the
    /// eyes the way it does in life. The constant part of e is taken out by the recenter.
    pub fn eye_anchored(&self, up_cm: f64, forward_cm: f64) -> Pose {
        let m = self.quat.to_rotation_matrix().map(f64::from);
        Pose {
            x: self.x + up_cm * m[3] - forward_cm * m[6],
            y: self.y + up_cm * m[4] - forward_cm * m[7],
            z: self.z + up_cm * m[5] - forward_cm * m[8],
            ..*self
        }
    }

    pub fn is_finite(&self) -> bool {
        [self.x, self.y, self.z, self.yaw, self.pitch, self.roll].iter().all(|v| v.is_finite()) && self.quat.is_finite()
    }
}
